import { useState } from "react";
import { ExternalLink, FileText } from "lucide-react";
import { Modal, Spinner } from "../../components/ui.tsx";
import { formatBytes } from "../../lib/format.ts";
import { fileUrl, useFileMeta } from "./financeData.ts";

const PREVIEWABLE = /^(application\/pdf|image\/(png|jpeg|gif|webp)|text\/plain|text\/csv)$/;

/** An invoice's attachments with an inline preview of PDFs, images and text. */
export default function FilesModal({ title, fileIds, onClose }: { title: string; fileIds: string[]; onClose: () => void }) {
  const [selected, setSelected] = useState(fileIds[0] ?? null);
  return (
    <Modal title={title} onClose={onClose} width="max-w-5xl">
      <div className="grid h-[70vh] grid-cols-1 gap-3 min-[1280px]:grid-cols-[240px_1fr]">
        <ul className="flex flex-col gap-1 overflow-auto">
          {fileIds.map((id) => (
            <FileItem key={id} id={id} active={id === selected} onSelect={() => setSelected(id)} />
          ))}
        </ul>
        <div className="min-h-0 overflow-hidden rounded border border-subtle bg-canvas">
          {selected ? <Preview key={selected} id={selected} /> : <p className="p-4 text-xs text-muted">No files.</p>}
        </div>
      </div>
    </Modal>
  );
}

function FileItem({ id, active, onSelect }: { id: string; active: boolean; onSelect: () => void }) {
  const meta = useFileMeta(id);
  return (
    <li>
      <button
        type="button"
        onClick={onSelect}
        className={`flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[12px] ${active ? "bg-elevated text-bright" : "text-primary hover:bg-hover"}`}
      >
        <FileText className="size-3.5 shrink-0 text-muted" aria-hidden />
        <span className="min-w-0 flex-1 truncate">{meta.data?.original_filename ?? (meta.error ? "Missing file" : "…")}</span>
        {meta.data && <span className="shrink-0 font-mono text-[10px] text-muted">{formatBytes(meta.data.size_bytes)}</span>}
      </button>
    </li>
  );
}

function Preview({ id }: { id: string }) {
  const meta = useFileMeta(id);
  if (meta.error) return <p className="p-4 text-xs text-accent-red">This file no longer exists.</p>;
  if (!meta.data) return <Spinner />;
  const { mime_type: mime, original_filename: name } = meta.data;
  const url = fileUrl(id);
  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center justify-between border-b border-subtle px-3 py-1.5 text-xs">
        <span className="truncate text-bright">{name}</span>
        <a href={url} target="_blank" rel="noopener noreferrer" className="flex items-center gap-1 text-accent-blue hover:underline">
          <ExternalLink className="size-3" aria-hidden /> Open
        </a>
      </div>
      {mime === "application/pdf" && !navigator.pdfViewerEnabled ? (
        <p className="p-4 text-xs text-muted">This browser cannot show PDFs inline. Use Open to view or download it.</p>
      ) : !PREVIEWABLE.test(mime) ? (
        <p className="p-4 text-xs text-muted">No preview for {mime}. Use Open to download it.</p>
      ) : mime.startsWith("image/") ? (
        <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto p-2">
          <img src={url} alt={name} className="max-h-full max-w-full object-contain" />
        </div>
      ) : (
        // PDFs need the browser's viewer, which a sandbox blocks; text gets no privileges.
        <iframe
          src={url}
          title={name}
          className="min-h-0 w-full flex-1 bg-white"
          {...(mime === "application/pdf" ? {} : { sandbox: "" })}
        />
      )}
    </div>
  );
}
