// Reading, checking and capturing the files attached to a report.

import { formatBytes } from "../../lib/format.ts";

// Same limits as the server (`github_api.rs`).
const MAX_PER_KIND = 5;
const MAX_TEXT_BYTES = 512 * 1024;
const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
/** Images travel as base64 in a request of up to 20 MB. */
const MAX_IMAGES_TOTAL_BYTES = 13 * 1024 * 1024;

const IMAGE_TYPES = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const IMAGE_TYPE_BY_EXT: Record<string, string> = {
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".gif": "image/gif",
};
export const ACCEPTED_EXTENSIONS = [".json", ".txt", ".log", ".md", ".png", ".jpg", ".jpeg", ".webp", ".gif"];

function inferMime(file: File): string {
  if (file.type) return file.type;
  const dot = file.name.lastIndexOf(".");
  if (dot < 0) return "";
  return IMAGE_TYPE_BY_EXT[file.name.slice(dot).toLowerCase()] ?? "";
}

export type Attachment =
  | { kind: "text"; filename: string; size: number; content: string }
  | { kind: "image"; filename: string; size: number; contentType: string; dataUrl: string };

function readDataUrl(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(reader.error ?? new Error("could not be read"));
    reader.readAsDataURL(file);
  });
}

/** Reads the files that fit next to `current`; `errors` says why the others do not. */
export async function readAttachments(
  files: File[],
  current: Attachment[],
): Promise<{ added: Attachment[]; errors: string[] }> {
  const added: Attachment[] = [];
  const errors: string[] = [];
  for (const file of files) {
    const all = [...current, ...added];
    const mime = inferMime(file);
    const kind = mime.startsWith("image/") ? "image" : "text";
    const same = all.filter((a) => a.kind === kind);
    const limit = kind === "image" ? MAX_IMAGE_BYTES : MAX_TEXT_BYTES;
    if (kind === "image" && !IMAGE_TYPES.includes(mime)) {
      errors.push(`${file.name}: only PNG, JPEG, WebP and GIF images can be attached`);
    } else if (file.size === 0) {
      errors.push(`${file.name}: the file is empty`);
    } else if (file.size > limit) {
      errors.push(`${file.name}: ${formatBytes(file.size)} is over the ${formatBytes(limit)} limit`);
    } else if (same.length >= MAX_PER_KIND) {
      errors.push(`${file.name}: up to ${MAX_PER_KIND} ${kind === "image" ? "images" : "text files"} can be attached`);
    } else if (kind === "image" && same.reduce((sum, a) => sum + a.size, file.size) > MAX_IMAGES_TOTAL_BYTES) {
      errors.push(`${file.name}: the images together are over the ${formatBytes(MAX_IMAGES_TOTAL_BYTES)} limit`);
    } else {
      try {
        added.push(
          kind === "image"
            ? {
                kind,
                filename: file.name,
                size: file.size,
                contentType: mime,
                dataUrl: await readDataUrl(file.type ? file : file.slice(0, file.size, mime)),
              }
            : { kind, filename: file.name, size: file.size, content: await file.text() },
        );
      } catch {
        errors.push(`${file.name}: the file could not be read`);
      }
    }
  }
  return { added, errors };
}

/** `2026-01-05-090455` in local time, for file names. */
export function fileStamp(d = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

/** Needs HTTPS (or localhost) and a desktop browser. */
export const canCaptureScreen = typeof navigator !== "undefined" && typeof navigator.mediaDevices?.getDisplayMedia === "function";

const toBlob = (canvas: HTMLCanvasElement, type: string, quality?: number) =>
  new Promise<Blob>((resolve, reject) =>
    canvas.toBlob((b) => (b ? resolve(b) : reject(new Error("The screenshot could not be encoded"))), type, quality),
  );

/**
 * Asks for a screen, window or tab and takes one picture of it. Returns `null` if the
 * person cancels.
 */
export async function captureScreen(): Promise<File | null> {
  let stream: MediaStream;
  try {
    stream = await navigator.mediaDevices.getDisplayMedia({ video: true });
  } catch (e) {
    if (e instanceof DOMException && (e.name === "AbortError" || e.name === "NotAllowedError")) return null;
    throw e;
  }
  try {
    const video = document.createElement("video");
    video.muted = true;
    video.srcObject = stream;
    await video.play();
    // Let the browser's picker and our own dialog disappear from the picture.
    await new Promise((resolve) => window.setTimeout(resolve, 400));
    const canvas = document.createElement("canvas");
    canvas.width = video.videoWidth;
    canvas.height = video.videoHeight;
    const context = canvas.getContext("2d");
    if (!context || !canvas.width) throw new Error("The screen could not be captured");
    context.drawImage(video, 0, 0);
    const name = `screenshot-${fileStamp()}`;
    const png = await toBlob(canvas, "image/png");
    // A large screen full of photos can exceed the limit as PNG.
    if (png.size <= MAX_IMAGE_BYTES) return new File([png], `${name}.png`, { type: "image/png" });
    return new File([await toBlob(canvas, "image/jpeg", 0.85)], `${name}.jpg`, { type: "image/jpeg" });
  } finally {
    for (const track of stream.getTracks()) track.stop();
  }
}
