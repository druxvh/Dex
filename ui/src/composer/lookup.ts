import { type Answer, answer, here, type Rates } from "./answers";

/** Longest that somebody waits for the rates of today. Then the last ones have to do. */
const PATIENCE_MS = 900;

/** What the box needs to work something out for Dex. */
type Source = { latest: { current: Rates | undefined }; refresh: () => Promise<void> };

/** A question that was asked aloud, and what the box has worked out. */
export type Spoken = { text: string; answer: Answer };

/**
 * Works out what somebody asked aloud, with the rates of today. `last` is what was asked before,
 * for whoever goes on with that: "and in euros?"
 */
export async function lookUp(
  text: string,
  last: Spoken | null,
  { latest, refresh }: Source,
): Promise<Spoken | null> {
  for (const question of [text, last && goOn(text, last.answer)]) {
    if (!question) continue;
    let found = answer(question, here(latest.current));
    if (found?.kind === "money") {
      await Promise.race([refresh(), new Promise((done) => setTimeout(done, PATIENCE_MS))]);
      found = answer(question, here(latest.current));
    }
    if (found) return { text: question, answer: found };
  }
  return null;
}

const INTO = /^(?:(?:and|or|now|what about|how about)[, ]+)*(?:in|to|into)\s+(.+?)[?.!\s]*$/i;
const MORE =
  /^(?:(?:and|then|now)[, ]+)*(plus|minus|times|multiplied by|divided by|[-+*/×÷])\s*(.+?)[?.!\s]*$/i;

/** Completes a question that goes on with the one before it, or returns null. */
export function goOn(text: string, last: Answer): string | null {
  const into = INTO.exec(text.trim())?.[1];
  if (into && ["money", "unit", "time"].includes(last.kind)) return `${last.asked} in ${into}`;
  const [, sign, number] = MORE.exec(text.trim()) ?? [];
  return sign && last.kind === "sum" ? `${last.copy} ${sign} ${number}` : null;
}
