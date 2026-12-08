import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Download, Eye, FileText } from "lucide-react";
import { api, call, workspaceFileUrl } from "../../api/client.ts";
import type { WorkspaceFile } from "../../api/types.ts";
import { EmptyState, ErrorBanner, Spinner } from "../../components/ui.tsx";
import { formatBytes, formatDateTime } from "../../lib/format.ts";

const TEXT = /\.(json|txt|csv|md|log|xml|html?)$/i;
const MAX_PREVIEW = 256 * 1024;

/** Files in an active or failed job's workspace, with inline previews for text. */
export default function WorkspaceFilesPanel({ jobId }: { jobId: string }) {
  const files = useQuery({
    queryKey: ["jobs", jobId, "workspace"],
    queryFn: () => call(api.GET("/api/v1/jobs/{id}/workspace", { params: { path: { id: jobId } } })),
  });
  const [preview, setPreview] = useState<WorkspaceFile | null>(null);

  if (files.error) return <ErrorBanner error={files.error} />;
  if (!files.data) return <Spinner />;
  if (files.data.length === 0) return <EmptyState>The workspace is empty.</EmptyState>;
  return (
    <div className="flex flex-col gap-3">
      <ul className="flex flex-col divide-y divide-[var(--border-subtle)] rounded border border-subtle">
        {files.data.map((f) => {
          const url = workspaceFileUrl(jobId, f.rel_path);
          const previewable = TEXT.test(f.name) && f.size_bytes <= MAX_PREVIEW;
          return (
            <li key={f.rel_path} className="flex items-center gap-2 px-3 py-2 text-[12px]">
              <FileText className="size-3.5 shrink-0 text-muted" aria-hidden />
              <span className="min-w-0 flex-1 truncate font-mono text-bright" title={f.rel_path}>
                {f.rel_path}
              </span>
              <span className="shrink-0 font-mono text-[11px] text-muted" title={formatDateTime(f.modified_at)}>
                {formatBytes(f.size_bytes)}
              </span>
              {previewable && (
                <button type="button" onClick={() => setPreview(preview?.rel_path === f.rel_path ? null : f)} className="text-muted hover:text-accent-blue" aria-label={`Preview ${f.name}`} title="Preview">
                  <Eye className="size-3.5" />
                </button>
              )}
              <a href={url} target="_blank" rel="noopener noreferrer" className="text-muted hover:text-accent-blue" aria-label={`Open ${f.name}`} title="Open / download">
                <Download className="size-3.5" />
              </a>
            </li>
          );
        })}
      </ul>
      {preview && <FilePreview url={workspaceFileUrl(jobId, preview.rel_path)} name={preview.name} />}
    </div>
  );
}

function FilePreview({ url, name }: { url: string; name: string }) {
  const text = useQuery({
    queryKey: ["file-preview", url],
    queryFn: async () => {
      const res = await fetch(url, { credentials: "include" });
      if (!res.ok) throw new Error(`Could not load ${name} (${res.status})`);
      const body = await res.text();
      if (!/\.json$/i.test(name)) return body;
      try {
        return JSON.stringify(JSON.parse(body), null, 2);
      } catch {
        return body;
      }
    },
  });
  if (text.error) return <ErrorBanner error={text.error} />;
  if (text.data === undefined) return <Spinner />;
  return (
    <pre className="max-h-96 overflow-auto rounded border border-subtle bg-canvas p-3 font-mono text-xs text-primary">{text.data}</pre>
  );
}
