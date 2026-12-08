import type { Package, PackageStatus } from "../../api/types.ts";

/** In delivery order. */
export const STATUSES: PackageStatus[] = ["ordered", "shipped", "in_transit", "out_for_delivery", "delivered", "cancelled"];

export const isActive = (p: Package) => p.status !== "delivered" && p.status !== "cancelled";

/** Only plain web links are rendered (the server enforces the same rule). */
export function safeUrl(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    const parsed = new URL(url);
    return parsed.protocol === "http:" || parsed.protocol === "https:" ? parsed.href : null;
  } catch {
    return null;
  }
}
