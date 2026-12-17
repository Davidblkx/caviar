import { useSearchParams } from "react-router-dom";
import PageHeader from "../components/PageHeader.tsx";
import { Tabs, inputCls } from "../components/ui.tsx";
import FinanceOverviewTab from "../features/finance/FinanceOverviewTab.tsx";
import AccountsCardsTab from "../features/finance/AccountsCardsTab.tsx";
import CategoriesMappingsTab from "../features/finance/CategoriesMappingsTab.tsx";
import UsersTab from "../features/finance/UsersTab.tsx";
import InvoicesTab from "../features/finance/InvoicesTab.tsx";
import LedgerTab from "../features/finance/LedgerTab.tsx";
import { useFinanceUsers, useOwner } from "../features/finance/financeData.ts";

const TABS = [
  { id: "overview", label: "Overview & budgets" },
  { id: "invoices", label: "Invoices" },
  { id: "ledger", label: "Ledger" },
  { id: "accounts", label: "Accounts & cards" },
  { id: "categories", label: "Categories & rules" },
  { id: "users", label: "Users" },
] as const;
type Tab = (typeof TABS)[number]["id"];
/** Tabs whose lists follow the household filter. */
const FILTERED: Tab[] = ["overview", "invoices", "ledger"];

export default function FinancePage() {
  const [params, setParams] = useSearchParams();
  const raw = params.get("tab");
  const tab: Tab = TABS.some((t) => t.id === raw) ? (raw as Tab) : "overview";
  const [owner, setOwner] = useOwner();
  const users = useFinanceUsers();

  const selectTab = (next: Tab) => {
    // Keep the household filter; drop the previous tab's own filters.
    const p = new URLSearchParams();
    if (next !== "overview") p.set("tab", next);
    const o = params.get("owner");
    if (o) p.set("owner", o);
    setParams(p, { replace: true });
  };

  return (
    <>
      <PageHeader
        title="Finance"
        actions={
          FILTERED.includes(tab) && (
            <select
              className={inputCls("h-8 w-44")}
              value={owner}
              onChange={(e) => setOwner(e.target.value)}
              aria-label="Household filter"
            >
              <option value="all">Everyone</option>
              <option value="shared">Shared only</option>
              {(users.data ?? []).map((u) => (
                <option key={u.id} value={u.id}>
                  {u.name}
                </option>
              ))}
            </select>
          )
        }
      />
      <div className="flex min-h-0 flex-1 flex-col">
        <Tabs tabs={[...TABS]} value={tab} onChange={selectTab} className="overflow-x-auto px-6 pt-3" />
        <div className="min-h-0 flex-1 overflow-auto p-6">
          {tab === "overview" && <FinanceOverviewTab owner={owner} />}
          {tab === "invoices" && <InvoicesTab key={owner} owner={owner} />}
          {tab === "ledger" && <LedgerTab owner={owner} />}
          {tab === "accounts" && <AccountsCardsTab />}
          {tab === "categories" && <CategoriesMappingsTab />}
          {tab === "users" && <UsersTab />}
        </div>
      </div>
    </>
  );
}
