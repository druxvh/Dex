import { chance } from "./chance";
import { code } from "./codes";
import { colour } from "./colours";
import { date } from "./dates";
import { money, ownCurrency, type Rates } from "./money";
import { withDigits } from "./numerals";
import { sum } from "./sums";
import type { Answer, Moment } from "./types";
import { unit } from "./units";
import { time } from "./zones";

export { RATES_URL, type Rates, readRates } from "./money";
export type { Answer, AnswerKind, Detail, Moment } from "./types";

/** Words around a question that change nothing about its answer. */
const BEFORE =
  /^(?:(?:hey |ok )?dex[, ]+|please |can you |could you |tell me |give me |show me |generate |create |make me |calculate |compute |work out )/i;
const QUESTION =
  /^(?:what(?:'|’)?s |what is |what are |how much is |how much are |how much does )/i;
const AFTER = /(?: please| for me| right now|(?<! from) now)$/i;

/** Two numbers with a meaning of their own: a day, a shop, all the time. */
const NAMED = /^(?:9[-/]11|7[-/]11|24\/7|50[-/]50|20\/20|80\/20)$/;
/** So has a pair like "737-800", which nobody would ask for as a difference. */
const PAIR = /^(\d+)-(\d+)$/;
/** Nobody asks that about one of those. */
const HOW_MUCH = /^how much /i;

/** The most particular ones come first. Sums are the last, as almost anything can be one. */
const READERS = [chance, code, colour, time, date, unit, money];
/** Nobody types more into a small box, and it is read again with every letter. */
const LONGEST = 500;

export const here = (rates?: Rates): Moment => ({
  now: new Date(),
  locale: undefined,
  zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  currency: ownCurrency(),
  ...(rates ? { rates } : {}),
});

/**
 * Works out what can be worked out without asking anyone: sums, units, money, dates, times,
 * colours, chance and codes. Returns null for everything else, and for anything that might be a
 * request.
 */
export function answer(text: string, moment: Moment = here()): Answer | null {
  if (text.length > LONGEST) return null;
  const found = work(text, moment);
  if (found) return found;
  // Whoever speaks says "twenty five", and some write it.
  const written = withDigits(text);
  return written === text ? null : work(written, moment);
}

function work(text: string, moment: Moment): Answer | null {
  let exact = text.trim();
  while (BEFORE.test(exact)) exact = exact.replace(BEFORE, "");
  // Who translates a text wants all of it, and "5!" is not 5.
  const translated = code(exact);
  if (translated) return translated;
  let said = exact.replace(/[?!.\s]+$/, "");
  if (said === "") return null;
  // "Now" is a question of its own.
  if (!/^\S+$/.test(said)) said = said.replace(AFTER, "");
  const bare = (words: string) => words.replace(QUESTION, "").trim();
  // Some of them need the question: "what day is it".
  for (const words of new Set([said, bare(said)])) {
    for (const read of READERS) {
      const found = read(words, moment);
      if (found) return found;
    }
  }
  // "What is 9/11?" and "what's 24/7" are no sums. Whoever types nothing else wants one.
  const pair = PAIR.exec(bare(said));
  const isNamed = NAMED.test(bare(said)) || (pair && Number(pair[1]) < Number(pair[2]));
  if (bare(said) !== said && isNamed && !HOW_MUCH.test(said)) return null;
  return sum(bare(exact), moment) ?? sum(bare(said), moment);
}
