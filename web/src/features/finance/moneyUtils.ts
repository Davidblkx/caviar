// Money is integer cents end to end. These helpers convert to and from what people type
// using string arithmetic only, so no binary floating point rounding can creep in.

const DECIMAL = /^(\d+)(?:[.,](\d{0,2}))?$/;
/** Thousands grouped with spaces, dots or commas, then a decimal part: "1 234,56", "1.234,56". */
const GROUPED = /^(\d{1,3}(?:([ .,])\d{3})+)(?:([.,])(\d{0,2}))?$/;

/**
 * `"12.45"`, `"12,45"`, `"12"`, `"1 234,50"` → cents. `null` for negatives, more than two
 * decimal places, or anything that is not a plain amount.
 */
export function parseDecimalToCents(raw: string): number | null {
  const text = raw.trim().replace(/\u00a0/g, " ");
  if (text === "") return null;
  let whole: string;
  let frac: string;
  const plain = DECIMAL.exec(text);
  if (plain) {
    whole = plain[1]!;
    frac = plain[2] ?? "";
  } else {
    const grouped = GROUPED.exec(text);
    if (!grouped) return null;
    const [, , group, decimal] = grouped;
    // "1.234.56" mixes up the separators. "1.234" or "12,345" could be a grouped whole
    // amount or three decimal places: only accept dot/comma grouping with a decimal part.
    if (group === decimal || (group !== " " && decimal === undefined)) return null;
    whole = grouped[1]!.replace(/[ .,]/g, "");
    frac = grouped[4] ?? "";
  }
  const digits = (whole.replace(/^0+(?=\d)/, "") + frac.padEnd(2, "0")).replace(/^0+(?=\d)/, "");
  const cents = Number(digits);
  return Number.isSafeInteger(cents) ? cents : null;
}

/** `1245` → `"12.45"`, for pre-filling an amount input. */
export function centsToDecimalInput(cents: number): string {
  const sign = cents < 0 ? "-" : "";
  const abs = Math.abs(Math.trunc(cents)).toString().padStart(3, "0");
  return `${sign}${abs.slice(0, -2)}.${abs.slice(-2)}`;
}
