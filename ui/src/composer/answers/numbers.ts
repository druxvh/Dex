/** How numbers are written, and read again. */

/** A number has at most 15 digits that mean something. The rest is rounding, as in 0.1 + 0.2. */
const DIGITS = 15;

const tidy = (value: number) =>
  Number.isInteger(value) ? value : Number(value.toPrecision(DIGITS));
const isExtreme = (value: number) =>
  Math.abs(value) > Number.MAX_SAFE_INTEGER || (value !== 0 && Math.abs(value) < 1e-9);

/** For people: 1,250.5. `digits` limits what is after the point. */
export function shown(value: number, locale: string | undefined, digits = 10): string {
  if (isExtreme(value))
    return value
      .toExponential(6)
      .replace(/\.?0+e/, "e")
      .replace("e+", "e");
  return new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(tidy(value));
}

/** For other applications: 1250.5. */
export const plain = (value: number) => String(tidy(value));

/** Four digits after the point are enough for a size, but a small one needs more. */
export function measured(value: number, locale: string | undefined): string {
  const size = Math.abs(value);
  if (size === 0 || size >= 1) return shown(value, locale, size >= 1000 ? 2 : 4);
  return shown(Number(value.toPrecision(4)), locale);
}

/** As Dex says it: "about 3.33", "minus 7". Nobody can listen to ten digits after the point. */
export function said(value: number): string {
  const size = Math.abs(value);
  const digits = size >= 1000 ? 0 : 2;
  const short = size !== 0 && size < 1 ? Number(size.toPrecision(3)) : Number(size.toFixed(digits));
  const isExact = Math.abs(short - size) <= size * 1e-9;
  const words = isExtreme(short)
    ? ({ notation: "compact", compactDisplay: "long", maximumFractionDigits: 2 } as const)
    : { maximumFractionDigits: 12 };
  const number = new Intl.NumberFormat("en-US", words).format(short);
  return `${isExact ? "" : "about "}${value < 0 ? "minus " : ""}${number}`;
}

const GROUPED = /^\d{1,3}(?:([,.'’\s])\d{3})(?:\1\d{3})*$/;

/**
 * Reads a number the way people write it: 1,250.5 or 1.250,5 or 1 250 or 3,5.
 *
 * A single comma separates thousands only if three digits follow and it can mean nothing else.
 */
export function read(text: string): number | null {
  const body = text.trim().replace(/^[−–—]/, "-");
  const parts = /^([+-]?)([\d.,'’\s]*\d)(e[+-]?\d+)?$/i.exec(body);
  if (!parts) return null;
  const [, sign = "", digits = "", power = ""] = parts;
  const mark = Math.max(digits.lastIndexOf("."), digits.lastIndexOf(","));
  const kinds = new Set(digits.replace(/\d/g, ""));
  let [whole, rest] = [digits, ""];
  if (mark >= 0) {
    const isOnly = digits.split(digits.charAt(mark)).length === 2;
    const isThousands = GROUPED.test(digits) && !(isOnly && digits.charAt(mark) === ".");
    if (!isThousands) [whole, rest] = [digits.slice(0, mark), digits.slice(mark + 1)];
  }
  const isGrouped = GROUPED.test(whole);
  if (!isGrouped && !/^\d*$/.test(whole)) return null;
  if (!/^\d*$/.test(rest) || kinds.size > 2) return null;
  const value = Number(`${sign}${whole.replace(/\D/g, "") || "0"}.${rest || "0"}${power}`);
  return Number.isFinite(value) ? value : null;
}
