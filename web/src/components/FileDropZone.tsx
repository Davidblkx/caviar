import { useRef, useState } from "react";
import { FileUp, X } from "lucide-react";
import { formatBytes } from "../lib/format.ts";

/** Drag-and-drop / click-to-pick file list. `accept` like [".csv", ".pdf"]. */
export default function FileDropZone({
  files,
  onChange,
  accept,
  multiple = true,
}: {
  files: File[];
  onChange: (files: File[]) => void;
  accept?: string[];
  multiple?: boolean;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [over, setOver] = useState(false);
  const [rejected, setRejected] = useState<string[]>([]);

  const add = (list: FileList | null) => {
    if (!list) return;
    const incoming = [...list];
    const ok = accept?.length
      ? incoming.filter((f) => accept.some((ext) => f.name.toLowerCase().endsWith(ext.toLowerCase())))
      : incoming;
    setRejected(incoming.filter((f) => !ok.includes(f)).map((f) => f.name));
    if (ok.length === 0) return;
    onChange(multiple ? [...files, ...ok] : ok.slice(0, 1));
  };

  return (
    <div className="flex flex-col gap-2">
      <button
        type="button"
        onClick={() => input.current?.click()}
        onDragOver={(e) => {
          e.preventDefault();
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          setOver(false);
          add(e.dataTransfer.files);
        }}
        className={`flex flex-col items-center gap-1 rounded border border-dashed p-5 text-[13px] transition-colors ${
          over ? "border-accent-blue bg-accent-blue/10 text-bright" : "border-strong text-muted hover:border-accent-blue hover:text-bright"
        }`}
      >
        <FileUp className="size-5" aria-hidden />
        <span>Drop {multiple ? "files" : "a file"} here or click to choose</span>
        {accept?.length ? <span className="font-mono text-[11px]">{accept.join(", ")}</span> : null}
      </button>
      <input
        ref={input}
        type="file"
        hidden
        multiple={multiple}
        accept={accept?.join(",")}
        onChange={(e) => {
          add(e.target.files);
          e.target.value = "";
        }}
      />
      {rejected.length > 0 && (
        <p className="text-[12px] text-accent-red">Not accepted: {rejected.join(", ")}</p>
      )}
      {files.length > 0 && (
        <ul className="flex flex-col gap-1">
          {files.map((f, i) => (
            <li key={`${f.name}-${i}`} className="flex items-center gap-2 rounded bg-canvas px-2 py-1 text-[12px]">
              <span className="min-w-0 flex-1 truncate text-bright">{f.name}</span>
              <span className="font-mono text-[11px] text-muted">{formatBytes(f.size)}</span>
              <button
                type="button"
                aria-label={`Remove ${f.name}`}
                onClick={() => onChange(files.filter((_, j) => j !== i))}
                className="text-muted hover:text-accent-red"
              >
                <X className="size-3.5" />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
