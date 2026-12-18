/** `base`, or "base (2)", "base (3)"… until no existing name matches (ignoring case). */
export function uniqueWorkflowName(base: string, existingNames: Iterable<string>): string {
  const taken = new Set([...existingNames].map((n) => n.trim().toLowerCase()));
  let name = base;
  for (let n = 2; taken.has(name.trim().toLowerCase()); n += 1) name = `${base} (${n})`;
  return name;
}
