// Finance queries and mutations. Every key starts with "finance", so the server's
// `domain.changed {domain: "finance"}` event refreshes them all.

import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useSearchParams } from "react-router-dom";
import { api, call, errorMessage } from "../../api/client.ts";
import type { components } from "../../api/schema";
import { useToast } from "../../components/Toast.tsx";

type S = components["schemas"];
export type FinanceUser = S["FinanceUserDto"];
export type Account = S["AccountDto"];
export type AccountInput = S["AccountInput"];
export type CreditCard = S["CreditCardDto"];
export type CreditCardInput = S["CreditCardInput"];
export type Category = S["CategoryDto"];
export type ProviderMapping = S["ProviderMappingDto"];
export type MatchMode = S["MatchMode"];
export type Budget = S["BudgetDto"];
export type BudgetInput = S["BudgetInput"];
export type BudgetFrequency = S["BudgetFrequency"];
export type Invoice = S["InvoiceDto"];
export type InvoiceInput = S["InvoiceInput"];
export type InvoiceStatus = S["InvoiceStatus"];
export type LedgerRow = S["LedgerRowDto"];
export type LedgerRowInput = S["LedgerRowInput"];
export type LedgerKind = S["LedgerKind"];
export type StoredFile = S["StoredFileDto"];

const STATIC = { staleTime: 30_000 };

export const useFinanceUsers = () =>
  useQuery({ queryKey: ["finance", "users"], queryFn: () => call(api.GET("/api/v1/finance/users")), ...STATIC });
export const useAccounts = () =>
  useQuery({ queryKey: ["finance", "accounts"], queryFn: () => call(api.GET("/api/v1/finance/accounts")), ...STATIC });
export const useCreditCards = () =>
  useQuery({
    queryKey: ["finance", "credit-cards"],
    queryFn: () => call(api.GET("/api/v1/finance/credit-cards")),
    ...STATIC,
  });
export const useCategories = () =>
  useQuery({
    queryKey: ["finance", "categories"],
    queryFn: () => call(api.GET("/api/v1/finance/categories")),
    ...STATIC,
  });
export const useProviderMappings = () =>
  useQuery({
    queryKey: ["finance", "provider-mappings"],
    queryFn: () => call(api.GET("/api/v1/finance/provider-mappings")),
    ...STATIC,
  });

/** Provider text as rules store and match it. */
export const normalizeProvider = (text: string): string => text.trim().toLowerCase();

/** Updates `existing`, or creates a rule when there is none for the pattern. */
export function saveProviderRule(
  existing: ProviderMapping | undefined,
  pattern: string,
  match_mode: MatchMode,
  category_id: string,
): Promise<ProviderMapping> {
  const body = { provider_pattern: normalizeProvider(pattern), match_mode, category_id };
  return existing
    ? call(api.PUT("/api/v1/finance/provider-mappings/{id}", { params: { path: { id: existing.id } }, body }))
    : call(api.POST("/api/v1/finance/provider-mappings", { body }));
}

// ------------------------------------------------------------ household filter

/** `all`, `shared` (unassigned only) or a finance user id; kept in `?owner=`. */
export type Owner = string;

export interface OwnerQuery {
  user_id?: string;
  shared_only?: boolean;
}

export function ownerQuery(owner: Owner): OwnerQuery {
  if (owner === "all") return {};
  if (owner === "shared") return { shared_only: true };
  return { user_id: owner };
}

/** Whether an item assigned to `userId` passes the filter. */
export function ownerIncludes(owner: Owner, userId: string | null | undefined): boolean {
  if (owner === "all") return true;
  if (owner === "shared") return !userId;
  return userId === owner;
}

export function useOwner(): [Owner, (owner: Owner) => void] {
  const [params, setParams] = useSearchParams();
  const owner = params.get("owner") ?? "all";
  return [
    owner,
    (next) => {
      const p = new URLSearchParams(params);
      if (next === "all") p.delete("owner");
      else p.set("owner", next);
      setParams(p, { replace: true });
    },
  ];
}

// ------------------------------------------------------------ mutations

/**
 * Runs one finance write with a toast and refreshes every finance query. Returns the
 * result, or `undefined` after showing the error.
 */
export function useFinanceAction() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  const run = async <T,>(key: string, send: () => Promise<T>, success?: string): Promise<T | undefined> => {
    setBusy(key);
    try {
      const out = await send();
      if (success) toast({ kind: "success", message: success });
      return out;
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
      return undefined;
    } finally {
      setBusy(null);
      void queryClient.invalidateQueries({ queryKey: ["finance"] });
    }
  };
  return { busy, run };
}

export const LEDGER_KINDS: readonly LedgerKind[] = ["expense", "income", "transfer_out", "transfer_in"];

export const LEDGER_KIND_LABEL: Record<LedgerKind, string> = {
  expense: "Expense",
  income: "Income",
  transfer_out: "Transfer out",
  transfer_in: "Transfer in",
};

/** Money moved between own accounts: in no budget, income or expense total. */
export const isTransfer = (kind: LedgerKind) => kind === "transfer_out" || kind === "transfer_in";
/** Money entering the account; the other kinds leave it, so they can pay invoices. */
export const isIncoming = (kind: LedgerKind) => kind === "income" || kind === "transfer_in";

/** `{id → name}` lookups for showing references. */
export function byId<T extends { id: string }>(items: T[] | undefined): Map<string, T> {
  return new Map((items ?? []).map((i) => [i.id, i]));
}

/** "1 invoice", "3 invoices". */
export const plural = (n: number, noun: string): string => `${n} ${noun}${n === 1 ? "" : "s"}`;

/** Empty text → `null`, for optional string fields. */
export const blankToNull = (s: string): string | null => (s.trim() === "" ? null : s.trim());

// ------------------------------------------------------------ invoices & ledger

export interface InvoiceFilter extends OwnerQuery {
  status?: InvoiceStatus;
  category_id?: string;
  provider?: string;
  limit?: number;
  offset?: number;
}

export const useInvoices = (filter: InvoiceFilter) =>
  useQuery({
    queryKey: ["finance", "invoices", filter],
    queryFn: () => call(api.GET("/api/v1/finance/invoices", { params: { query: filter } })),
  });

export interface LedgerFilter extends OwnerQuery {
  kind?: LedgerKind;
  account_id?: string;
  credit_card_id?: string;
  category_id?: string;
  search?: string;
  from?: string;
  to?: string;
  limit?: number;
  offset?: number;
}

export const useLedger = (filter: LedgerFilter, enabled = true) =>
  useQuery({
    queryKey: ["finance", "ledger", filter],
    queryFn: () => call(api.GET("/api/v1/finance/ledger", { params: { query: filter } })),
    enabled,
  });

/** A stored file's name and type (content is at `fileUrl`). */
export const useFileMeta = (id: string) =>
  useQuery({
    queryKey: ["files", id],
    queryFn: () => call(api.GET("/api/v1/files/{id}/meta", { params: { path: { id } } })),
    staleTime: Infinity,
  });

export const fileUrl = (id: string) => `/api/v1/files/${id}`;

/** What is still owed on an invoice. */
export const remainingCents = (i: Invoice) => Math.max(0, i.amount_cents - i.paid_cents);

/** Still to be paid or reconciled: undefined, not paid, partially paid or overdue. */
export const isOpen = (i: Invoice) => i.status !== "paid" && i.status !== "cancelled";

/** Statuses a person sets by hand; the others follow from payments and the due date. */
export const MANUAL_STATUSES = ["undefined", "unpaid", "paid", "cancelled"] as const satisfies readonly InvoiceStatus[];
export type ManualStatus = (typeof MANUAL_STATUSES)[number];

/** Today as `YYYY-MM-DD` in local time. */
export function today(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** The configured default currency (from the summary, which every finance view loads). */
export function useDefaultCurrency(): string {
  const summary = useQuery({
    queryKey: ["finance", "summary", "current", "all"],
    queryFn: () => call(api.GET("/api/v1/finance/summary")),
    staleTime: 60_000,
  });
  return summary.data?.currency ?? "EUR";
}
