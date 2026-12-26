import type { Answer } from "./types";

const COIN = /^(?:flip|toss)(?: a)? coin$|^coin flip$|^heads or tails$/i;
const DICE = /^(?:roll )?(?:a )?(\d{1,2})?d(\d{1,4})(?: ?([+-]) ?(\d{1,4}))?$/i;
const DIE = /^roll(?: a)? (?:dice|die)$/i;
const BETWEEN =
  /^(?:a )?random(?: number)?(?: (?:between|from))? (\d{1,9}) ?(?:-|–|to|and) ?(\d{1,9})$/i;
const ONE_OF = /^(?:pick|choose)(?: one)?(?: of| from| between) (.+)$/i;
const PASSWORD = /^(?:new |random )?password(?: (\d{1,3}))?$/i;
const UUID = /^(?:new |random )?(?:uuid|guid)$/i;

const LETTERS = "abcdefghijklmnopqrstuvwxyz";
const SETS = [LETTERS, LETTERS.toUpperCase(), "0123456789", "!@#$%^&*()-_=+[]{};:,.?/"];

/** A whole number from 0 up to `below`. All are equally likely, which `%` alone would not do. */
function random(below: number): number {
  const fair = Math.floor(2 ** 32 / below) * below;
  const value = new Uint32Array(1);
  do crypto.getRandomValues(value);
  while ((value[0] ?? 0) >= fair);
  return (value[0] ?? 0) % below;
}

const pick = <T>(from: ArrayLike<T>): T => from[random(from.length)] as T;

function password(length: number): string {
  // At least one of each kind, because many websites want that.
  const all = SETS.join("");
  const signs = Array.from({ length }, (_, index) => pick(SETS[index] ?? all));
  for (let last = signs.length - 1; last > 0; last--) {
    const other = random(last + 1);
    [signs[last], signs[other]] = [signs[other] as string, signs[last] as string];
  }
  return signs.join("");
}

/** Leaves something to chance: "flip a coin", "2d6+1", "random 1-100", "password 20", "uuid". */
export function chance(text: string): Answer | null {
  const said = text.trim();
  if (said.length > 200) return null;
  const card = (asked: string, value: string, note?: string): Answer => ({
    kind: "chance",
    asked,
    value,
    copy: value,
    again: true,
    ...(note ? { note } : {}),
  });
  if (COIN.test(said)) return card("Coin", pick(["Heads", "Tails"]));
  if (UUID.test(said)) return card("UUID", crypto.randomUUID());

  const dice = DICE.exec(said);
  if (dice || DIE.test(said)) {
    const [, count = "1", sides = "6", sign, more = "0"] = dice ?? [];
    if (Number(sides) < 2 || Number(count) < 1) return null;
    const rolls = Array.from({ length: Number(count) }, () => random(Number(sides)) + 1);
    const extra = Number(more) * (sign === "-" ? -1 : 1);
    const total = rolls.reduce((sum, roll) => sum + roll, extra);
    const asked = `${count === "1" ? "" : count}d${sides}${sign ? ` ${sign} ${more}` : ""}`;
    return card(asked, String(total), rolls.length > 1 ? rolls.join(" + ") : undefined);
  }
  const between = BETWEEN.exec(said);
  if (between) {
    const [low = 0, high = 0] = [Number(between[1]), Number(between[2])].sort((a, b) => a - b);
    return card(`From ${low} to ${high}`, String(low + random(high - low + 1)));
  }
  const choices = ONE_OF.exec(said)?.[1]
    ?.split(/\s*(?:,|\bor\b|\band\b)\s*/i)
    .filter(Boolean);
  if (choices && choices.length > 1) return card(`One of ${choices.length}`, pick(choices));

  const length = PASSWORD.exec(said);
  if (!length) return null;
  const characters = Math.min(128, Math.max(8, Number(length[1] ?? 20)));
  return card(`Password, ${characters} characters`, password(characters), "Made on your Mac");
}
