import { evaluate, isFunction } from "./calc";
import { plain, shown, said as spoken } from "./numbers";
import type { Answer, Moment } from "./types";

/** Words that stand for a sign. */
const SPOKEN: [RegExp, string][] = [
  [/\bplus\b/g, "+"],
  [/\bminus\b/g, "-"],
  [/\b(?:times|multiplied by)\b/g, "*"],
  [/\b(?:divided by|over)\b/g, "/"],
  [/\bto the power of\b/g, "^"],
  [/\bsquared\b/g, "^2"],
  [/\bcubed\b/g, "^3"],
  [/\bper ?cent\b/g, "%"],
  [/\b(?:the )?square root of\b/g, "sqrt "],
  [/([\d)])\s*x\s*(?=[\d(])/g, "$1*"],
];
const MONEY = /[$€£¥₹]/g;
/** They look like sums: 2026-12-25, 1.2.3, 555-1234. */
const NO_SUM = /^(?:\d+([-/.])\d+(?:\1\d+)+|\d{3}-\d{4})$/;
/** Thousands, as in 1,250,000, and in India 12,50,000. */
const GROUPS = /\b\d{1,3}(?:,\d{2,3})*,\d{3}\b/g;
const PERCENT_OF = /^([\d.]+)\s*%\s*of\s+(.+)$/;
const PERCENT_OFF = /^([\d.]+)\s*%\s*off(?:\s+of)?\s+(.+)$/;
/** "18% GST on 1200" */
const PERCENT_ON =
  /^([\d.]+)\s*%\s*(?:tip|tax|vat|gst|interest|commission|service)\s+(?:on|of|for)\s+(.+)$/;
const SPLIT =
  /^split\s+(.+?)\s+(?:by|between|among|for)\s+(\d+)(?:\s+(?:people|persons|friends|ways|of us))?$/;

/**
 * Works out "12*(3+4)", "15% of 240", "20% off $80" and "47 times 19".
 *
 * Every word has to belong to the sum, so that a request with a number in it stays a request.
 */
export function sum(text: string, { locale }: Moment): Answer | null {
  let said = text.toLowerCase().replace(/^=/, "").replace(/=\s*$/, "").trim();
  if (said === "" || said.length > 160 || NO_SUM.test(said)) return null;
  const money = new Set(said.match(MONEY));
  if (money.size > 1) return null;
  said = said.replace(MONEY, "");
  // Before an "x" between two numbers means times.
  said = said.replace(/\b0x[\da-f]+\b/g, (hex) => String(Number(hex)));
  for (const [words, sign] of SPOKEN) said = said.replace(words, sign);
  // Inside of a function, a comma separates two numbers.
  if (!said.includes("(") || !/[a-z]/.test(said)) {
    said = said.replace(GROUPS, (number) => number.replaceAll(",", ""));
  }

  const added = PERCENT_ON.exec(said);
  const base = added && evaluate(added[2] ?? "");
  const value =
    added && base !== null ? (base * Number(added[1])) / 100 : (part(said) ?? whole(said));
  if (value === null || !Number.isFinite(value)) return null;
  const [currency = ""] = money;
  const write = (amount: number) =>
    `${amount < 0 ? "−" : ""}${currency}${shown(Math.abs(amount), locale, currency ? 2 : 10)}`;
  const rounded = currency ? Math.round(value * 100) / 100 : value;
  const speak = (amount: number) =>
    // "$26.67" is what people read, and what the voice reads as dollars and cents.
    currency ? `${currency}${shown(amount, "en-US", 2)}` : spoken(amount);
  return {
    kind: "sum",
    asked: text.trim(),
    value: write(value),
    copy: plain(rounded),
    say: `That is ${speak(value)}.`,
    ...(added && base !== null
      ? {
          note: `${write(base + value)} in total`,
          say: `That is ${speak(value)}, and ${speak(base + value)} in total.`,
        }
      : {}),
  };
}

/** "15% of 240", "20% off 80" and "split 120 by 4". */
function part(said: string): number | null {
  const split = SPLIT.exec(said);
  const [shared, people] = [split && evaluate(split[1] ?? ""), Number(split?.[2])];
  if (typeof shared === "number" && people > 0) return shared / people;
  const [of, off] = [PERCENT_OF.exec(said), PERCENT_OFF.exec(said)];
  const base = evaluate((of ?? off)?.[2] ?? "");
  const percent = Number((of ?? off)?.[1]);
  if (base === null || Number.isNaN(percent)) return null;
  return of ? (base * percent) / 100 : base * (1 - percent / 100);
}

function whole(said: string): number | null {
  const names = said.match(/[a-z]+/g) ?? [];
  const hasWork = /[-+*/^%!×÷√]/.test(said.replace(/^[-+]/, "")) || names.some(isFunction);
  return /\d|pi|π/.test(said) && hasWork ? evaluate(said) : null;
}
