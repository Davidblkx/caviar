import { useEffect, useRef, useState } from "react";
import { Button, Field, Modal, inputClass } from "./ui.tsx";
import { ROOT_LABEL, folderTreeOptions, type FolderLike } from "../lib/folderUtils.ts";

/** Any folder by its path, or the root (`null`). */
export function FolderSelect({
  folders,
  value,
  excludeSubtreeOf,
  onChange,
}: {
  folders: readonly FolderLike[];
  value: string | null;
  /** Leave out this folder and everything inside it. */
  excludeSubtreeOf?: string;
  onChange: (folderId: string | null) => void;
}) {
  const options = folderTreeOptions(folders, excludeSubtreeOf);
  const missing = !!value && !options.some((o) => o.id === value);
  return (
    <select className={inputClass} value={value ?? ""} onChange={(e) => onChange(e.target.value || null)} aria-label="Folder">
      <option value="">{ROOT_LABEL} (no folder)</option>
      {missing && (
        <option value={value} disabled>
          Deleted folder
        </option>
      )}
      {options.map((o) => (
        <option key={o.id} value={o.id}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

/** Creates a folder, or renames (and optionally moves) an existing one. */
export function FolderFormModal({
  folder,
  parentId,
  folders,
  placeholder = "Finance",
  onClose,
  onSubmit,
}: {
  /** The folder to rename; `null` creates one. */
  folder: FolderLike | null;
  parentId: string | null;
  folders: readonly FolderLike[];
  /** Example name. */
  placeholder?: string;
  onClose: () => void;
  /** Resolves to whether it was saved; the modal then closes. */
  onSubmit: (name: string, parentId: string | null) => Promise<boolean>;
}) {
  const [name, setName] = useState(folder?.name ?? "");
  const [parent, setParent] = useState(parentId);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  // Runs after the modal focused its panel.
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  const submit = async () => {
    if (!name.trim() || busy) return;
    setBusy(true);
    const ok = await onSubmit(name.trim(), parent);
    setBusy(false);
    if (ok) onClose();
  };

  return (
    <Modal
      title={folder ? "Rename folder" : "New folder"}
      onClose={onClose}
      width="max-w-md"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy} disabled={!name.trim()} onClick={() => void submit()}>
            {folder ? "Save" : "Create"}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <Field label="Name" required>
          <input ref={input} className={inputClass} value={name} onChange={(e) => setName(e.target.value)} placeholder={placeholder} />
        </Field>
        <Field label="Inside">
          <FolderSelect folders={folders} value={parent} excludeSubtreeOf={folder?.id} onChange={setParent} />
        </Field>
      </form>
    </Modal>
  );
}

/** Picks where to move an item or folder. */
export function MoveToFolderModal({
  title,
  currentFolderId,
  excludeFolderId,
  folders,
  onClose,
  onMove,
}: {
  title: string;
  currentFolderId: string | null;
  /** The folder being moved, which cannot go inside itself. */
  excludeFolderId?: string;
  folders: readonly FolderLike[];
  onClose: () => void;
  /** Resolves to whether it was moved; the modal then closes. */
  onMove: (targetFolderId: string | null) => Promise<boolean>;
}) {
  const [target, setTarget] = useState(currentFolderId);
  const [busy, setBusy] = useState(false);

  const move = async () => {
    setBusy(true);
    const ok = await onMove(target);
    setBusy(false);
    if (ok) onClose();
  };

  return (
    <Modal
      title={title}
      onClose={onClose}
      width="max-w-md"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy} disabled={target === currentFolderId} onClick={() => void move()}>
            Move
          </Button>
        </>
      }
    >
      <Field label="Folder">
        <FolderSelect folders={folders} value={target} excludeSubtreeOf={excludeFolderId} onChange={setTarget} />
      </Field>
    </Modal>
  );
}
