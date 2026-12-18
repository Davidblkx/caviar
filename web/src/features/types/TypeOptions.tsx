import type { CustomType } from "../../api/types.ts";
import type { FolderMap } from "../../lib/folderUtils.ts";
import { sortTypesByPath, typeQualifiedName } from "./typeModel.ts";

/**
 * Types as `<option>`s by qualified name. When some are local to the workflow being edited,
 * they come first in a group of their own: they may share a name with a global type.
 */
export default function TypeOptions({ types, folders }: { types: readonly CustomType[]; folders: FolderMap }) {
  const sorted = sortTypesByPath(types, folders);
  const options = (list: CustomType[]) =>
    list.map((t) => (
      <option key={t.id} value={t.id}>
        {typeQualifiedName(t, folders)}
      </option>
    ));
  const local = sorted.filter((t) => t.workflow_id);
  const global = sorted.filter((t) => !t.workflow_id);
  if (local.length === 0) return options(global);
  return (
    <>
      <optgroup label="This workflow">{options(local)}</optgroup>
      {global.length > 0 && <optgroup label="Global">{options(global)}</optgroup>}
    </>
  );
}
