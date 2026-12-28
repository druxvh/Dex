import type { Answer, Moment } from "./types";

/** A day without a time or a place. `month` begins at 0, as in JavaScript. */
export type Day = { year: number; month: number; day: number };

const MONTHS =
  "january february march april may june july august september october november december".split(
    " ",
  );
const WEEKDAYS = "sunday monday tuesday wednesday thursday friday saturday".split(" ");
/** Days with a name that are on the same date every year. */
const HOLIDAYS = new Map<string, [month: number, day: number]>([
  ["new year", [0, 1]],
  ["new years day", [0, 1]],
  ["valentines day", [1, 14]],
  ["halloween", [9, 31]],
  ["christmas eve", [11, 24]],
  ["christmas", [11, 25]],
  ["xmas", [11, 25]],
  ["new years eve", [11, 31]],
]);
/** Days with a name that depends on today. */
const NEAR = new Map([
  ["today", 0],
  ["now", 0],
  ["tomorrow", 1],
  ["yesterday", -1],
]);
const LENGTH_MS = 86_400_000;

/** Days since 1970. Counting with them, no change to summer time can get in the way. */
const count = ({ year, month, day }: Day) => {
  // `Date.UTC` would take the year 26 for 1926.
  const date = new Date(0);
  return Math.round(date.setUTCFullYear(year, month, day) / LENGTH_MS);
};
const fromCount = (days: number): Day => {
  const date = new Date(days * LENGTH_MS);
  return { year: date.getUTCFullYear(), month: date.getUTCMonth(), day: date.getUTCDate() };
};
const exists = (day: Day) => JSON.stringify(fromCount(count(day))) === JSON.stringify(day);
const iso = ({ year, month, day }: Day) =>
  [
    String(year).padStart(4, "0"),
    ...[month + 1, day].map((part) => String(part).padStart(2, "0")),
  ].join("-");

/** The day it is for the user. */
export function today({ now, zone }: Moment): Day {
  const parts = new Intl.DateTimeFormat("en-US", { timeZone: zone }).formatToParts(now);
  const get = (type: string) => Number(parts.find((part) => part.type === type)?.value);
  return { year: get("year"), month: get("month") - 1, day: get("day") };
}

const write = (day: Day, locale: string | undefined, options: Intl.DateTimeFormatOptions) =>
  new Intl.DateTimeFormat(locale, { ...options, timeZone: "UTC" }).format(count(day) * LENGTH_MS);
const SHORT = { weekday: "short", day: "numeric", month: "short", year: "numeric" } as const;
const LONG = { weekday: "long", day: "numeric", month: "long", year: "numeric" } as const;

const many = (number: number, one: string) => `${number} ${one}${number === 1 ? "" : "s"}`;

function weekOf(day: Day): number {
  // The week belongs to the year that its Thursday is in.
  const thursday = count(day) - ((count(day) + 3) % 7) + 3;
  const first = count({ year: fromCount(thursday).year, month: 0, day: 1 });
  return 1 + Math.floor((thursday - first) / 7);
}

/** Reads "dec 25", "25 december 2027", "2026-12-25", "friday", "christmas" and "tomorrow". */
export function readDay(text: string, now: Day, looksBack = false): Day | null {
  const said = text
    .toLowerCase()
    .replace(/['’.,]/g, " ")
    .replace(/\b(\d+)(?:st|nd|rd|th)\b/g, "$1")
    .replace(/\b(?:on|the|of) /g, "")
    .replace(/\bnew year s\b/, "new years")
    .replace(/\bvalentine s\b/, "valentines")
    .replace(/\s+/g, " ")
    .trim();
  const near = NEAR.get(said);
  if (near !== undefined) return fromCount(count(now) + near);

  const holiday = HOLIDAYS.get(said) ?? HOLIDAYS.get(`${said} day`);
  if (holiday) return resolve(holiday[0], holiday[1], undefined, now, looksBack);

  const written = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(said);
  if (written) {
    const [, year, month, day] = written.map(Number);
    return resolve((month ?? 0) - 1, day ?? 0, year, now, looksBack);
  }
  const words = /^(?:([a-z]+) (\d{1,2})|(\d{1,2}) ([a-z]+))(?: (\d{4}))?$/.exec(said);
  const month = nameIn(MONTHS, words?.[1] ?? words?.[4]);
  if (words && month >= 0) {
    const year = words[5] ? Number(words[5]) : undefined;
    return resolve(month, Number(words[2] ?? words[3]), year, now, looksBack);
  }
  const weekday = nameIn(WEEKDAYS, /^(?:next |this |last )?([a-z]+)$/.exec(said)?.[1]);
  if (weekday < 0) return null;
  const current = (count(now) + 4) % 7; // 1970 began on a Thursday
  const ahead = ((weekday - current + 6) % 7) + 1;
  const back = ((current - weekday + 6) % 7) + 1;
  return fromCount(count(now) + (looksBack ? -back : ahead));
}

/** Finds a month or a weekday by its name, or at least the first three letters of it. */
const nameIn = (names: string[], said = "") =>
  said.length < 3 ? -1 : names.findIndex((name) => name.startsWith(said));

/** Without a year it is the next one, or the last one if somebody looks back. */
function resolve(
  month: number,
  day: number,
  year: number | undefined,
  now: Day,
  looksBack: boolean,
): Day | null {
  if (year !== undefined) return exists({ year, month, day }) ? { year, month, day } : null;
  const step = looksBack ? -1 : 1;
  // Up to eight, because of 29 February.
  for (let passed = 0; passed <= 8; passed++) {
    const found = { year: now.year + passed * step, month, day };
    if (exists(found) && (count(found) - count(now)) * step >= 0) return found;
  }
  return null;
}

const UNIT = "(days?|weeks?|months?|years?)";

function add(day: Day, number: number, unit: string): Day {
  if (unit.startsWith("day")) return fromCount(count(day) + number);
  if (unit.startsWith("week")) return fromCount(count(day) + number * 7);
  const months = day.year * 12 + day.month + number * (unit.startsWith("year") ? 12 : 1);
  const [year, month] = [Math.floor(months / 12), ((months % 12) + 12) % 12];
  // A month after 31 January is the last day of February.
  const last = fromCount(count({ year, month: month + 1, day: 0 })).day;
  return { year, month, day: Math.min(day.day, last) };
}

const TODAY =
  /^(?:today|date|what(?:'s| is) (?:the date|today|today's date|the date today)|what day is (?:it|today)(?: today)?)$/;
const UNTIL =
  /^(?:how many )?(?:(days?|weeks?) )?(?:left )?(?:until|till|to|before|since|after) (.+)$|^how long (?:until|till|to|since) (.+)$/;
const BETWEEN = /^(?:how many )?(days?|weeks?) (?:between|from) (.+) (?:and|to|until) (.+)$/;
const SHIFTED = new RegExp(`^(.+?) ?([+-]) ?(\\d{1,5}) ?${UNIT}$`);
const FROM_NOW = new RegExp(`^(?:in )?(\\d{1,5}) ${UNIT}(?: (from now|from today|ago))?$`);
const FROM_DAY = new RegExp(`^(\\d{1,5}) ${UNIT} (from|after|before) (.+)$`);
const WEEKDAY =
  /^(?:(?:what|which) (?:day|weekday|date)(?: of the week)?|when) (?:is|was|will be) (.+)$/;

/** Answers "days until christmas", "today + 45 days", "3 weeks from now" and "what day is 25 dec". */
export function date(text: string, moment: Moment): Answer | null {
  const said = text.trim().toLowerCase().replace(/’/g, "'").replace(/\s+/g, " ");
  if (said.length > 80) return null;
  const now = today(moment);
  const asked = text.trim();
  if (TODAY.test(said)) {
    const start = count({ year: now.year, month: 0, day: 1 });
    const answer = card("Today", now, now, moment, LONG);
    const note = `Week ${weekOf(now)}, day ${count(now) - start + 1}`;
    return { ...answer, note, say: `Today is ${write(now, "en-US", LONG)}.` };
  }
  if (said === "tomorrow" || said === "yesterday") {
    const day = readDay(said, now);
    return day && { ...card(asked, day, now, moment), note: `Week ${weekOf(day)}` };
  }
  const weekday = WEEKDAY.exec(said);
  if (weekday) {
    const day = readDay(weekday[1] ?? "", now, / was /.test(said));
    return day && card(asked, day, now, moment, LONG);
  }
  const between = BETWEEN.exec(said);
  if (between) {
    const start = readDay(between[2] ?? "", now);
    const end = start && readDay(between[3] ?? "", start);
    if (start && end) return span(asked, start, end, between[1] ?? "", moment);
  }
  const until = UNTIL.exec(said);
  if (until && (until[1] || until[3])) {
    const looksBack = /\b(?:since|after)\b/.test(said);
    const day = readDay(until[2] ?? until[3] ?? "", now, looksBack);
    return day && span(asked, now, day, until[1] ?? "days", moment);
  }
  return later(said, asked, now, moment);
}

function later(said: string, asked: string, now: Day, moment: Moment): Answer | null {
  const shifted = SHIFTED.exec(said);
  const start = shifted && readDay(shifted[1] ?? "", now);
  if (start) {
    const number = Number(shifted[3]) * (shifted[2] === "-" ? -1 : 1);
    return card(asked, add(start, number, shifted[4] ?? ""), now, moment);
  }
  const fromNow = FROM_NOW.exec(said);
  if (fromNow && (fromNow[3] || said.startsWith("in "))) {
    const number = Number(fromNow[1]) * (fromNow[3] === "ago" ? -1 : 1);
    return card(asked, add(now, number, fromNow[2] ?? ""), now, moment);
  }
  const fromDay = FROM_DAY.exec(said);
  const base = fromDay && readDay(fromDay[4] ?? "", now);
  if (!base) return null;
  const number = Number(fromDay[1]) * (fromDay[3] === "before" ? -1 : 1);
  return card(asked, add(base, number, fromDay[2] ?? ""), now, moment);
}

/** An answer that is a day. */
function card(
  asked: string,
  day: Day,
  now: Day,
  { locale }: Moment,
  options: Intl.DateTimeFormatOptions = SHORT,
): Answer {
  const away = count(day) - count(now);
  const near = { "0": "Today", "1": "Tomorrow", "-1": "Yesterday" }[String(away)];
  const note = near ?? (away > 0 ? `In ${many(away, "day")}` : `${many(-away, "day")} ago`);
  const value = write(day, locale, options);
  return {
    kind: "date",
    asked,
    value,
    copy: value,
    note,
    details: [{ label: "ISO", value: iso(day) }],
    say: `That is ${write(day, "en-US", LONG)}.`,
  };
}

/** An answer that is the time between two days. */
function span(asked: string, start: Day, end: Day, unit: string, { locale }: Moment): Answer {
  const days = Math.abs(count(end) - count(start));
  const isWeeks = unit.startsWith("week");
  const value = isWeeks ? many(Math.round((days / 7) * 10) / 10, "week") : many(days, "day");
  const [weeks, rest] = [Math.floor(days / 7), days % 7];
  const other = isWeeks
    ? many(days, "day")
    : `${many(weeks, "week")}${rest ? ` and ${many(rest, "day")}` : ""}`;
  const note = `${write(end, locale, SHORT)}${days >= 14 ? `, ${other}` : ""}`;
  return { kind: "date", asked, value, copy: value, note, say: `That is ${value}.` };
}
