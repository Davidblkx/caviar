import { useState, type FormEvent } from "react";
import { Check, Pencil, Plus, Trash2, X } from "lucide-react";
import { api, call } from "../../api/client.ts";
import { Button, Card, EmptyState, ErrorBanner, Spinner, inputCls } from "../../components/ui.tsx";
import { CategoryPill, Pill, confirmDelete } from "./common.tsx";
import {
  blankToNull,
  byId,
  useCategories,
  useFinanceAction,
  useProviderMappings,
  type Category,
  type MatchMode,
  type ProviderMapping,
} from "./financeData.ts";

const SWATCHES = ["#61afef", "#98c379", "#e5c07b", "#e06c75", "#c678dd", "#56b6c2", "#d19a66", "#abb2bf"];

export default function CategoriesMappingsTab() {
  const categories = useCategories();
  const mappings = useProviderMappings();
  const error = categories.error ?? mappings.error;
  if (error) return <ErrorBanner error={error} />;
  if (!categories.data || !mappings.data) return <Spinner />;
  return (
    <div className="grid grid-cols-1 gap-4 min-[1280px]:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
      <CategoriesCard categories={categories.data} />
      <MappingsCard mappings={mappings.data} categories={categories.data} />
    </div>
  );
}

// ----------------------------------------------------------------- categories

function CategoriesCard({ categories }: { categories: Category[] }) {
  const { busy, run } = useFinanceAction();
  const [editing, setEditing] = useState<string | null>(null);
  return (
    <Card title="Categories" bodyClassName="">
      <div className="border-b border-subtle p-3">
        <CategoryForm key="new" onDone={() => undefined} />
      </div>
      {categories.length === 0 ? (
        <EmptyState>No categories yet.</EmptyState>
      ) : (
        <ul className="divide-y divide-[var(--border-subtle)]">
          {categories.map((c) =>
            editing === c.id ? (
              <li key={c.id} className="p-3">
                <CategoryForm category={c} onDone={() => setEditing(null)} />
              </li>
            ) : (
              <li key={c.id} className="flex items-center gap-2 px-4 py-2">
                <span className="min-w-0 flex-1"><CategoryPill category={c} /></span>
                <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(c.id)} aria-label={`Edit ${c.name}`} />
                <Button
                  size="sm"
                  variant="ghost"
                  icon={Trash2}
                  busy={busy === c.id}
                  className="hover:text-accent-red"
                  aria-label={`Delete ${c.name}`}
                  onClick={() =>
                    confirmDelete(`category "${c.name}"`) &&
                    void run(c.id, () => call(api.DELETE("/api/v1/finance/categories/{id}", { params: { path: { id: c.id } } })), "Category deleted")
                  }
                />
              </li>
            ),
          )}
        </ul>
      )}
    </Card>
  );
}

function CategoryForm({ category, onDone }: { category?: Category; onDone: () => void }) {
  const [name, setName] = useState(category?.name ?? "");
  const [color, setColor] = useState(category?.color ?? SWATCHES[0]!);
  const [icon, setIcon] = useState(category?.icon ?? "");
  const { busy, run } = useFinanceAction();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    const body = { name: name.trim(), color, icon: blankToNull(icon) };
    const ok = await run(
      "save",
      () =>
        category
          ? call(api.PUT("/api/v1/finance/categories/{id}", { params: { path: { id: category.id } }, body }))
          : call(api.POST("/api/v1/finance/categories", { body })),
      category ? "Category updated" : `Added ${body.name}`,
    );
    if (ok) {
      if (!category) {
        setName("");
        setIcon("");
      }
      onDone();
    }
  };

  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-wrap items-center gap-2">
      <input
        type="color"
        value={color}
        onChange={(e) => setColor(e.target.value)}
        className="h-8 w-9 shrink-0 cursor-pointer rounded border border-subtle bg-canvas p-0.5"
        aria-label="Color"
      />
      <input className={inputCls("w-12 text-center")} value={icon} onChange={(e) => setIcon(e.target.value)} placeholder="🏷" maxLength={4} aria-label="Icon (emoji)" />
      <input className={inputCls("min-w-32 flex-1")} value={name} onChange={(e) => setName(e.target.value)} placeholder={category ? "Name" : "New category"} aria-label="Category name" />
      {category ? (
        <>
          <Button type="submit" size="sm" variant="primary" icon={Check} busy={busy === "save"} disabled={!name.trim()} aria-label="Save category" />
          <Button size="sm" variant="ghost" icon={X} onClick={onDone} aria-label="Cancel" />
        </>
      ) : (
        <Button type="submit" size="sm" variant="primary" icon={Plus} busy={busy === "save"} disabled={!name.trim()}>
          Add
        </Button>
      )}
    </form>
  );
}

// ------------------------------------------------------------------- mappings

function MappingsCard({ mappings, categories }: { mappings: ProviderMapping[]; categories: Category[] }) {
  const { busy, run } = useFinanceAction();
  const [editing, setEditing] = useState<string | null>(null);
  const categoryMap = byId(categories);
  return (
    <Card title="Provider → category rules" bodyClassName="">
      <div className="border-b border-subtle p-3">
        {categories.length === 0 ? (
          <p className="text-xs text-muted">Create a category first.</p>
        ) : (
          <MappingForm key="new" categories={categories} onDone={() => undefined} />
        )}
        <p className="mt-2 text-[11px] text-muted">
          New invoices and ledger rows without a category get one from the first matching rule. Matching ignores case.
        </p>
      </div>
      {mappings.length === 0 ? (
        <EmptyState>No rules yet.</EmptyState>
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full text-[13px]">
            <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
              <tr>
                <th className="px-4 py-2 font-medium">Provider pattern</th>
                <th className="px-2 py-2 font-medium">Match</th>
                <th className="px-2 py-2 font-medium">Category</th>
                <th className="px-4 py-2" />
              </tr>
            </thead>
            <tbody>
              {mappings.map((m) =>
                editing === m.id ? (
                  <tr key={m.id} className="border-b border-subtle last:border-0">
                    <td colSpan={4} className="p-3">
                      <MappingForm mapping={m} categories={categories} onDone={() => setEditing(null)} />
                    </td>
                  </tr>
                ) : (
                  <tr key={m.id} className="border-b border-subtle last:border-0">
                    <td className="px-4 py-2 font-mono text-xs text-bright">{m.provider_pattern}</td>
                    <td className="px-2 py-2"><Pill tone={m.match_mode === "exact" ? "blue" : "purple"}>{m.match_mode}</Pill></td>
                    <td className="px-2 py-2"><CategoryPill category={categoryMap.get(m.category_id)} fallback={m.category_name ?? "Deleted category"} /></td>
                    <td className="px-4 py-2">
                      <div className="flex justify-end gap-0.5">
                        <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(m.id)} aria-label={`Edit rule ${m.provider_pattern}`} />
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Trash2}
                          busy={busy === m.id}
                          className="hover:text-accent-red"
                          aria-label={`Delete rule ${m.provider_pattern}`}
                          onClick={() =>
                            confirmDelete(`the rule for "${m.provider_pattern}"`) &&
                            void run(m.id, () => call(api.DELETE("/api/v1/finance/provider-mappings/{id}", { params: { path: { id: m.id } } })), "Rule deleted")
                          }
                        />
                      </div>
                    </td>
                  </tr>
                ),
              )}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  );
}

function MappingForm({
  mapping,
  categories,
  onDone,
}: {
  mapping?: ProviderMapping;
  categories: Category[];
  onDone: () => void;
}) {
  const [pattern, setPattern] = useState(mapping?.provider_pattern ?? "");
  const [mode, setMode] = useState<MatchMode>(mapping?.match_mode ?? "contains");
  const [categoryId, setCategoryId] = useState(mapping?.category_id ?? categories[0]?.id ?? "");
  const { busy, run } = useFinanceAction();
  const valid = pattern.trim() !== "" && categoryId !== "";

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!valid) return;
    const body = { provider_pattern: pattern.trim(), match_mode: mode, category_id: categoryId };
    const ok = await run(
      "save",
      () =>
        mapping
          ? call(api.PUT("/api/v1/finance/provider-mappings/{id}", { params: { path: { id: mapping.id } }, body }))
          : call(api.POST("/api/v1/finance/provider-mappings", { body })),
      mapping ? "Rule updated" : "Rule added",
    );
    if (ok) {
      if (!mapping) setPattern("");
      onDone();
    }
  };

  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-wrap items-center gap-2">
      <input className={inputCls("min-w-40 flex-[2] font-mono")} value={pattern} onChange={(e) => setPattern(e.target.value)} placeholder="edp comercial" aria-label="Provider pattern" />
      <select className={inputCls("w-28")} value={mode} onChange={(e) => setMode(e.target.value as MatchMode)} aria-label="Match mode">
        <option value="contains">contains</option>
        <option value="exact">exact</option>
      </select>
      <span className="text-muted" aria-hidden>→</span>
      <select className={inputCls("min-w-32 flex-1")} value={categoryId} onChange={(e) => setCategoryId(e.target.value)} aria-label="Category">
        {categories.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
      </select>
      {mapping ? (
        <>
          <Button type="submit" size="sm" variant="primary" icon={Check} busy={busy === "save"} disabled={!valid} aria-label="Save rule" />
          <Button size="sm" variant="ghost" icon={X} onClick={onDone} aria-label="Cancel" />
        </>
      ) : (
        <Button type="submit" size="sm" variant="primary" icon={Plus} busy={busy === "save"} disabled={!valid}>
          Add rule
        </Button>
      )}
    </form>
  );
}
