/** Numbers in words, as people say them: "twenty five", "a hundred and ten", "3 million". */

const UNITS = (
  "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen " +
  "sixteen seventeen eighteen nineteen"
).split(" ");
const TENS = "twenty thirty forty fifty sixty seventy eighty ninety".split(" ");

/** Larger ones, which multiply what is before them. */
export const SCALES = new Map([
  ["hundred", 100],
  ["thousand", 1e3],
  ["lakh", 1e5],
  ["lakhs", 1e5],
  ["million", 1e6],
  ["crore", 1e7],
  ["crores", 1e7],
  ["billion", 1e9],
  ["trillion", 1e12],
]);

const small = (word: string) => UNITS.indexOf(word);
const ten = (word: string) => (TENS.indexOf(word) + 2) * 10;
const isTen = (word: string) => TENS.includes(word);
/** 1,250 and 1.5, but no date and no version. */
const DIGITS = /^\d{1,3}(?:,\d{2,3})*(?:\.\d+)?$|^\d+(?:\.\d+)?$/;

type Word = { text: string; at: number; end: number };

/** Writes the numbers in `text` with digits. Everything else stays as it is. */
export function withDigits(text: string): string {
  const words: Word[] = Array.from(text.matchAll(/\d[\d.,]*\d|\d|[a-z]+/gi), (match) => ({
    text: match[0].toLowerCase(),
    at: match.index,
    end: match.index + match[0].length,
  }));
  let written = "";
  let done = 0;
  for (let index = 0; index < words.length; ) {
    const found = numberAt(text, words, index);
    const [first, last] = [words[index], words[index + (found?.count ?? 1) - 1]];
    if (found && first && last) {
      written += text.slice(done, first.at) + String(found.value);
      done = last.end;
    }
    index += found?.count ?? 1;
  }
  return written + text.slice(done);
}

/** Reads the number that begins with a word, and says how many words it takes. */
function numberAt(
  text: string,
  words: Word[],
  start: number,
): { value: number; count: number } | null {
  /** The word after so many, if only a space or a hyphen is between them. */
  const next = (index: number) => {
    const [before, word] = [words[index - 1], words[index]];
    if (!word || (index > start && !/^[\s-]+$/.test(text.slice(before?.end, word.at)))) return "";
    return word.text;
  };
  const first = next(start);
  const isArticle = first === "a" || first === "an";
  // "A hundred", but not "a mile".
  if (isArticle && !SCALES.has(next(start + 1))) return null;
  let index = start;
  /** What is complete, and the part below the next thousand. */
  let [total, part] = [0, 0];
  let isWord = false;
  if (isArticle) {
    part = 1;
    index += 1;
  } else if (DIGITS.test(first)) {
    part = Number(first.replaceAll(",", ""));
    index += 1;
  }
  for (;;) {
    const word = next(index);
    const scale = SCALES.get(word);
    const room = part % 100;
    if (small(word) >= 0 && (room === 0 || (room >= 20 && room % 10 === 0 && small(word) < 10))) {
      // "Two three" are two numbers, and "zero" is one of its own.
      if (index > start && small(word) === 0) break;
      part += small(word);
    } else if (isTen(word) && room === 0) part += ten(word);
    else if (scale && index > start) {
      part *= scale;
      if (scale >= 1000) [total, part] = [total + part, 0];
    } else if (word === "and" && isWord && room === 0 && isPart(next(index + 1))) {
      index += 1;
      continue;
    } else break;
    isWord = true;
    index += 1;
  }
  if (!isWord) return null; // digits alone stay as they are
  let value = total + part;
  if (next(index) === "point" && small(next(index + 1)) >= 0 && small(next(index + 1)) < 10) {
    let digits = "";
    for (index += 1; small(next(index)) >= 0 && small(next(index)) < 10; index++) {
      digits += small(next(index));
    }
    value = Number(`${value}.${digits}`);
  }
  return { value, count: index - start };
}

/** What can follow "a hundred and". */
const isPart = (word: string) => small(word) > 0 || isTen(word);
