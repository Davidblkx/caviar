const formatters = new Map<string, Intl.NumberFormat>();

function formatter(currency: string): Intl.NumberFormat | null {
  const code = currency.toUpperCase();
  let f = formatters.get(code);
  if (!f) {
    try {
      f = new Intl.NumberFormat(undefined, { style: "currency", currency: code });
    } catch {
      return null;
    }
    formatters.set(code, f);
  }
  return f;
}

/** Formats integer cents for display only (the API always speaks integer cents). */
export function formatMoney(cents: number, currency: string): string {
  const f = formatter(currency);
  const units = cents / 100;
  return f ? f.format(units) : `${units.toFixed(2)} ${currency.toUpperCase()}`;
}

export default function MoneyText({
  cents,
  currency,
  className = "",
  signed,
}: {
  cents: number;
  currency: string;
  className?: string;
  /** Colors positive green and negative red. */
  signed?: boolean;
}) {
  const tone = signed ? (cents < 0 ? "text-accent-red" : cents > 0 ? "text-accent-green" : "") : "";
  return <span className={`font-mono tabular-nums ${tone} ${className}`}>{formatMoney(cents, currency)}</span>;
}
