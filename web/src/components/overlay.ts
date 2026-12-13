// Stacking for overlays (drawers and modals) that may open on top of each other, e.g. a
// type editor drawer opened from inside a modal: Escape closes only the topmost one.

import { useEffect, useRef } from "react";

const stack: symbol[] = [];

/**
 * Registers an open overlay: `onClose` runs on Escape while it is the topmost one. The
 * latest `onClose` is always used, so callers may pass an inline arrow function.
 */
export function useOverlayLayer(onClose: () => void): void {
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });
  useEffect(() => {
    const id = Symbol("overlay");
    stack.push(id);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && stack[stack.length - 1] === id) {
        e.stopImmediatePropagation();
        close.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      stack.splice(stack.indexOf(id), 1);
    };
  }, []);
}
