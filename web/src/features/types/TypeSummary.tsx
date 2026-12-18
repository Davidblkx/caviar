import type { CustomType, CustomTypeKind } from "../../api/types.ts";
import { kindLabel, type TypesById } from "./typeModel.ts";
import { useTypeFoldersById } from "./typesApi.ts";

const CHIP = "rounded border border-subtle bg-elevated px-1.5 py-0.5 font-mono text-[11px]";

/** `Struct` or `Enum` pill. */
export function TypeKindBadge({ kind, className = "" }: { kind: CustomTypeKind; className?: string }) {
  const color = kind === "enum" ? "text-accent-purple" : "text-accent-blue";
  return (
    <span className={`rounded-full border border-subtle bg-elevated px-2 py-0.5 text-[10px] font-semibold tracking-wide uppercase ${color} ${className}`}>
      {kind === "enum" ? "Enum" : "Struct"}
    </span>
  );
}

/** `4 fields` or `5 options`. */
export function typeSize(t: CustomType): string {
  const [n, noun] = t.kind === "enum" ? [t.enum_values.length, "option"] : [t.fields.length, "field"];
  return `${n} ${noun}${n === 1 ? "" : "s"}`;
}

/** A type's fields or options as small chips. */
export function TypeContents({ type, typesById }: { type: CustomType; typesById: TypesById }) {
  const foldersById = useTypeFoldersById();
  return (
    <div className="flex flex-wrap gap-1">
      {type.enum_values.map((o) => (
        <span key={o.value} className={`${CHIP} text-bright`} title={o.description}>
          {o.value}
        </span>
      ))}
      {type.fields.map((f) => (
        <span key={f.name} className={CHIP} title={f.description}>
          <span className="text-bright">{f.name}</span>
          {f.required && <span className="text-accent-red">*</span>}
          <span className="text-muted">: {kindLabel(f.field_type, typesById, foldersById)}</span>
        </span>
      ))}
    </div>
  );
}
