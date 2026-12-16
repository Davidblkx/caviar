// Typed HTTP client for `/api/v1/*`, generated from the server's OpenAPI document
// (`src/api/schema.d.ts`). Every call sends the session cookie; a 401 from any endpoint
// but login/me signs the app out.

import createClient, { type Middleware } from "openapi-fetch";
import type { paths } from "./schema";

/** A failed API call, parsed from the server's `ApiErrorResponse`. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly details: unknown;

  constructor(status: number, code: string, message: string, details?: unknown) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.details = details;
  }
}

let unauthorizedHandler: (() => void) | null = null;

/** Called by the auth layer: invoked whenever the session turns out to be gone. */
export function setUnauthorizedHandler(handler: (() => void) | null) {
  unauthorizedHandler = handler;
}

const AUTH_PROBES = ["/api/v1/auth/login", "/api/v1/auth/me"];

function noticeUnauthorized(url: string, status: number) {
  if (status !== 401) return;
  const path = new URL(url, window.location.origin).pathname;
  if (!AUTH_PROBES.includes(path)) unauthorizedHandler?.();
}

const authMiddleware: Middleware = {
  onResponse({ request, response }) {
    noticeUnauthorized(request.url, response.status);
    return undefined;
  },
};

export const api = createClient<paths>({
  baseUrl: window.location.origin,
  credentials: "include",
});
api.use(authMiddleware);

function toApiError(response: Response, body: unknown): ApiError {
  if (body && typeof body === "object" && "error" in body) {
    const b = body as { error?: unknown; code?: unknown; details?: unknown };
    return new ApiError(
      response.status,
      typeof b.code === "string" ? b.code : "error",
      typeof b.error === "string" ? b.error : response.statusText,
      b.details,
    );
  }
  const fallback =
    response.status === 429
      ? "Too many attempts. Wait a moment and try again."
      : `Request failed (${response.status} ${response.statusText})`;
  return new ApiError(response.status, "http_error", fallback);
}

/**
 * Unwraps an `api.GET/POST/...` result: returns the data or throws an {@link ApiError}.
 * Bodiless successes (204) resolve to `undefined`.
 */
export async function call<T>(
  request: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  let result;
  try {
    result = await request;
  } catch (e) {
    throw new ApiError(0, "network", e instanceof Error ? e.message : "Network error");
  }
  const { data, error, response } = result;
  if (!response.ok || error !== undefined) throw toApiError(response, error);
  return data as T;
}

/**
 * Sends `multipart/form-data` (file uploads) to an API path, e.g.
 * `/api/v1/workflows/{id}/run`, `/api/v1/jobs/{id}/resume` or `/api/v1/files`.
 */
export async function postForm<T>(path: string, form: FormData): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, { method: "POST", body: form, credentials: "include" });
  } catch (e) {
    throw new ApiError(0, "network", e instanceof Error ? e.message : "Network error");
  }
  noticeUnauthorized(response.url || path, response.status);
  const text = await response.text();
  let body: unknown = undefined;
  if (text) {
    try {
      body = JSON.parse(text);
    } catch {
      body = text;
    }
  }
  if (!response.ok) throw toApiError(response, body);
  return body as T;
}

/** Fetches a file from an API path, with the file name the server suggests. */
export async function fetchFile(path: string): Promise<{ blob: Blob; filename: string | null }> {
  let response: Response;
  try {
    response = await fetch(path, { credentials: "include" });
  } catch (e) {
    throw new ApiError(0, "network", e instanceof Error ? e.message : "Network error");
  }
  noticeUnauthorized(response.url || path, response.status);
  if (!response.ok) throw toApiError(response, await response.json().catch(() => undefined));
  const filename = /filename="([^"]+)"/.exec(response.headers.get("content-disposition") ?? "")?.[1] ?? null;
  return { blob: await response.blob(), filename };
}

/** A form with `files` parts plus an optional JSON field (`input` / `payload`). */
export function filesForm(files: File[], jsonField?: string, json?: unknown): FormData {
  const form = new FormData();
  if (jsonField && json !== undefined) form.append(jsonField, JSON.stringify(json));
  for (const file of files) form.append("files", file, file.name);
  return form;
}

/** URL of a job workspace file (downloads and inline previews). */
export function workspaceFileUrl(jobId: string, relPath: string): string {
  const encoded = relPath.split("/").map(encodeURIComponent).join("/");
  return `/api/v1/jobs/${jobId}/workspace/${encoded}`;
}

export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  if (error instanceof Error) return error.message;
  return String(error);
}
