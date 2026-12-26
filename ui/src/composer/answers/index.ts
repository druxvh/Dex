import { chance } from "./chance";
import { code } from "./codes";
import { colour } from "./colours";
import { date } from "./dates";
import { sum } from "./sums";
import type { Answer, Moment } from "./types";
import { unit } from "./units";
import { time } from "./zones";

export type { Answer, AnswerKind, Detail, Moment } from "./types";

/** Words around a question that change nothing about its answer. */
const BEFORE =
  /^(?:(?:hey |ok )?dex[, ]+|please |can you |could you |tell me |calculate |compute |work out )/i;
const QUESTION = /^(?:what(?:'|’)?s |what is |what are |how much is |how much are )/i;

/** The most particular ones come first. A sum can be made of almost anything. */
const READERS = [chance, code, colour, time, date, unit, sum];
/** Nobody types more into a small box, and it is read again with every letter. */
const LONGEST = 500;

export const here = (): Moment => ({
  now: new Date(),
  locale: undefined,
  zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
});

/**
 * Works out what can be worked out without asking anyone: sums, units, dates, times, colours,
 * chance and codes. Returns null for everything else, and for anything that might be a request.
 */
export function answer(text: string, moment: Moment = here()): Answer | null {
  if (text.length > LONGEST) return null;
  let said = text.trim().replace(/[?!.\s]+$/, "");
  while (BEFORE.test(said)) said = said.replace(BEFORE, "");
  if (said === "") return null;
  const bare = said.replace(QUESTION, "").trim();
  // Some of them need the question: "what day is it".
  for (const words of new Set([said, bare])) {
    for (const read of READERS) {
      const found = read(words, moment);
      if (found) return found;
    }
  }
  return null;
}
