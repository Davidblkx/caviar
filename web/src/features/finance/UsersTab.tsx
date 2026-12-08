import { useState, type FormEvent } from "react";
import { Check, Info, Pencil, Plus, Trash2, X } from "lucide-react";
import { api, call } from "../../api/client.ts";
import { Button, Card, EmptyState, ErrorBanner, Spinner, inputCls } from "../../components/ui.tsx";
import { confirmDelete } from "./common.tsx";
import { useFinanceAction, useFinanceUsers, type FinanceUser } from "./financeData.ts";

export default function UsersTab() {
  const users = useFinanceUsers();
  const { busy, run } = useFinanceAction();
  const [editing, setEditing] = useState<string | null>(null);
  if (users.error) return <ErrorBanner error={users.error} />;
  if (!users.data) return <Spinner />;
  return (
    <Card title="Household users" className="max-w-2xl" bodyClassName="">
      <div className="flex flex-col gap-2 border-b border-subtle p-3">
        <p className="flex items-start gap-2 text-xs text-muted">
          <Info className="mt-px size-3.5 shrink-0" aria-hidden />
          Profiles for filtering and per-person budgets, not login accounts. Anything without a user is shared.
        </p>
        <UserForm onDone={() => undefined} />
      </div>
      {users.data.length === 0 ? (
        <EmptyState>No users: everything is shared.</EmptyState>
      ) : (
        <ul className="divide-y divide-[var(--border-subtle)]">
          {users.data.map((u) =>
            editing === u.id ? (
              <li key={u.id} className="p-3"><UserForm user={u} onDone={() => setEditing(null)} /></li>
            ) : (
              <li key={u.id} className="flex items-center gap-2 px-4 py-2 text-[13px]">
                <span className="flex-1 text-bright">{u.name}</span>
                <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(u.id)} aria-label={`Rename ${u.name}`} />
                <Button
                  size="sm"
                  variant="ghost"
                  icon={Trash2}
                  busy={busy === u.id}
                  className="hover:text-accent-red"
                  aria-label={`Delete ${u.name}`}
                  onClick={() =>
                    confirmDelete(`user "${u.name}"`) &&
                    void run(u.id, () => call(api.DELETE("/api/v1/finance/users/{id}", { params: { path: { id: u.id } } })), "User deleted")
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

function UserForm({ user, onDone }: { user?: FinanceUser; onDone: () => void }) {
  const [name, setName] = useState(user?.name ?? "");
  const { busy, run } = useFinanceAction();
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    const body = { name: name.trim() };
    const ok = await run(
      "save",
      () =>
        user
          ? call(api.PUT("/api/v1/finance/users/{id}", { params: { path: { id: user.id } }, body }))
          : call(api.POST("/api/v1/finance/users", { body })),
      user ? "User renamed" : `Added ${body.name}`,
    );
    if (ok) {
      if (!user) setName("");
      onDone();
    }
  };
  return (
    <form onSubmit={(e) => void submit(e)} className="flex items-center gap-2">
      <input className={inputCls("flex-1")} value={name} onChange={(e) => setName(e.target.value)} placeholder={user ? "Name" : "New user, e.g. Ana"} aria-label="User name" />
      {user ? (
        <>
          <Button type="submit" size="sm" variant="primary" icon={Check} busy={busy === "save"} disabled={!name.trim()} aria-label="Save" />
          <Button size="sm" variant="ghost" icon={X} onClick={onDone} aria-label="Cancel" />
        </>
      ) : (
        <Button type="submit" size="sm" variant="primary" icon={Plus} busy={busy === "save"} disabled={!name.trim()}>Add</Button>
      )}
    </form>
  );
}
