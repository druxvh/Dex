import type { Answer, Moment } from "./types";

/** What people call a time zone when they do not name a city that has one. */
const PLACES: Record<string, string> = {
  "America/New_York":
    "nyc, ny, new york city, boston, miami, atlanta, washington, dc, philadelphia, est, edt, et, eastern",
  "America/Chicago": "austin, dallas, houston, new orleans, cst, cdt, ct, central",
  "America/Denver": "mst, mdt, mt, mountain, salt lake city",
  "America/Los_Angeles":
    "la, sf, san francisco, seattle, portland, san diego, las vegas, silicon valley, california, pst, pdt, pt, pacific",
  "America/Toronto": "montreal, ottawa",
  "America/Sao_Paulo": "brazil, rio, rio de janeiro",
  "Europe/London": "uk, england, britain, scotland, edinburgh, manchester, bst",
  "Europe/Berlin": "germany, munich, hamburg, frankfurt, cologne",
  "Europe/Paris": "france, cet, cest",
  "Europe/Madrid": "spain, barcelona",
  "Europe/Rome": "italy, milan",
  "Europe/Amsterdam": "netherlands, holland",
  "Europe/Zurich": "switzerland, geneva",
  "Europe/Dublin": "ireland",
  "Europe/Lisbon": "portugal",
  "Europe/Stockholm": "sweden",
  "Europe/Oslo": "norway",
  "Europe/Copenhagen": "denmark",
  "Europe/Helsinki": "finland",
  "Europe/Warsaw": "poland",
  "Europe/Athens": "greece, eet",
  "Europe/Istanbul": "turkey",
  "Europe/Kyiv": "ukraine, kiev",
  "Europe/Moscow": "russia",
  "Asia/Kolkata":
    "india, kolkata, calcutta, mumbai, delhi, new delhi, bangalore, bengaluru, chennai, hyderabad, pune, ahmedabad, ist",
  "Asia/Karachi": "pakistan",
  "Asia/Dhaka": "bangladesh",
  "Asia/Colombo": "sri lanka",
  "Asia/Kathmandu": "nepal",
  "Asia/Dubai": "uae, abu dhabi",
  "Asia/Riyadh": "saudi arabia",
  "Asia/Jerusalem": "israel, tel aviv",
  "Asia/Shanghai": "china, beijing, shenzhen",
  "Asia/Hong_Kong": "hk",
  "Asia/Taipei": "taiwan",
  "Asia/Tokyo": "japan, osaka, kyoto, jst",
  "Asia/Seoul": "korea, south korea, kst",
  "Asia/Bangkok": "thailand, hanoi",
  "Asia/Ho_Chi_Minh": "vietnam, saigon",
  "Asia/Singapore": "sgt",
  "Asia/Jakarta": "indonesia",
  "Asia/Manila": "philippines",
  "Asia/Kuala_Lumpur": "malaysia",
  "Africa/Cairo": "egypt",
  "Africa/Johannesburg": "south africa, cape town",
  "Africa/Lagos": "nigeria",
  "Africa/Nairobi": "kenya",
  "Australia/Sydney": "australia, canberra, aest, aedt",
  "Pacific/Auckland": "new zealand, nz, wellington",
  "Pacific/Honolulu": "hawaii",
  UTC: "utc, gmt, zulu",
};

const same = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[.']/g, "")
    .replace(/[_\s]+/g, " ")
    .trim();

let known: Map<string, string> | undefined;

/** Every city that has a time zone, and the names above. Read once, when somebody first asks. */
function zones(): Map<string, string> {
  if (known) return known;
  known = new Map();
  for (const zone of Intl.supportedValuesOf("timeZone")) {
    known.set(same(zone), zone);
    known.set(same(zone.split("/").at(-1) ?? ""), zone);
  }
  for (const [zone, names] of Object.entries(PLACES)) {
    for (const name of names.split(", ")) known.set(name, zone);
  }
  return known;
}

type Place = { zone: string; name: string };

/** Finds "tokyo", "new york", "PST" and "Asia/Tokyo". */
export function placeOf(text: string): Place | null {
  const key = same(text.replace(/^the /i, ""));
  const zone = zones().get(key);
  if (!zone) return null;
  // Short names are abbreviations. The others are written the way names are.
  const isShort = key.length <= 3 || /^(?:aest|aedt|cest)$/.test(key);
  const name = isShort
    ? key.toUpperCase()
    : text.trim().replace(/(^|[\s/-])\p{L}/gu, (first) => first.toUpperCase());
  return { zone, name };
}

/** How far the clocks of a place are ahead of UTC, in minutes. */
export function aheadOfUtc(zone: string, at: Date): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: zone,
    hourCycle: "h23",
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "numeric",
    minute: "numeric",
  }).formatToParts(at);
  const get = (type: string) => Number(parts.find((part) => part.type === type)?.value);
  const there = Date.UTC(get("year"), get("month") - 1, get("day"), get("hour"), get("minute"));
  return Math.round(there / 60_000) - Math.floor(at.getTime() / 60_000);
}

const clock = (at: Date, zone: string, locale: string | undefined) =>
  new Intl.DateTimeFormat(locale, { timeZone: zone, hour: "numeric", minute: "2-digit" }).format(
    at,
  );
const weekday = (at: Date, zone: string, locale: string | undefined) =>
  new Intl.DateTimeFormat(locale, {
    timeZone: zone,
    weekday: "short",
    day: "numeric",
    month: "short",
  }).format(at);

/** "3 h 30 min ahead" of the user. */
function difference(minutes: number): string {
  if (minutes === 0) return "same time as here";
  const [hours, rest] = [Math.floor(Math.abs(minutes) / 60), Math.abs(minutes) % 60];
  const length = [hours && `${hours} h`, rest && `${rest} min`].filter(Boolean).join(" ");
  return `${length} ${minutes > 0 ? "ahead" : "behind"}`;
}

const HERE =
  /^(?:(?:the )?time(?: now)?|now|(?:the )?current time|what time is it(?: now)?|what(?:'s| is) the time)$/i;
const THERE = [
  /^(?:what(?:'s| is) the |what )?(?:current )?time(?: is it| now)? (?:in|at|for) (.+)$/i,
  /^(?:current )?time (.+)$/i,
  /^(.+?) (?:current )?time(?: now)?$/i,
];
const CLOCK = String.raw`(\d{1,2})(?:[:.](\d{2}))? ?(am|pm|a\.m\.|p\.m\.)?`;
/** "3pm in tokyo", "3pm london in new york", "15:00 utc to ist" */
const MOVED = new RegExp(`^${CLOCK}(?: (?:in )?(.+?))?(?: time)? (?:in|to) (.+?)(?: time)?$`, "i");
/** "3pm tokyo time" */
const ELSEWHERE = new RegExp(`^${CLOCK} (.+?)(?: time)?$`, "i");

/** Answers "time in tokyo", "what time is it in new york" and "3pm london in tokyo". */
export function time(text: string, moment: Moment): Answer | null {
  const said = text.trim().replace(/’/g, "'").replace(/\s+/g, " ");
  if (said.length > 60) return null;
  const { now, locale, zone } = moment;
  if (HERE.test(said)) {
    const value = clock(now, zone, locale);
    const note = weekday(now, zone, locale);
    const say = `It is ${clock(now, zone, "en-US")}.`;
    return { kind: "time", asked: "Here", value, copy: value, note, say };
  }
  const moved = MOVED.exec(said);
  const elsewhere = ELSEWHERE.exec(said);
  const answer =
    (moved && meeting(moved, moved[4], moved[5], moment)) ??
    (elsewhere && meeting(elsewhere, elsewhere[4], undefined, moment));
  if (answer) return answer;
  for (const form of THERE) {
    const place = placeOf(form.exec(said)?.[1] ?? "");
    if (!place) continue;
    const value = clock(now, place.zone, locale);
    const apart = aheadOfUtc(place.zone, now) - aheadOfUtc(zone, now);
    const note = `${weekday(now, place.zone, locale)}, ${difference(apart)}`;
    const say = `It is ${clock(now, place.zone, "en-US")} in ${place.name}.`;
    return { kind: "time", asked: place.name, value, copy: value, note, say };
  }
  return null;
}

/** Turns the time at one place into that at another. Without a place it is the user's own. */
function meeting(
  [, hours, minutes, half]: RegExpExecArray,
  from: string | undefined,
  to: string | undefined,
  { now, locale, zone }: Moment,
): Answer | null {
  // "5 in in cm" is no time of day.
  if (!half && !minutes) return null;
  const here = { zone, name: "" };
  const start = from ? placeOf(from) : here;
  const end = to ? placeOf(to) : here;
  let hour = Number(hours);
  if (!start || !end || hour > (half ? 12 : 23) || (half && hour === 0)) return null;
  if (half) hour = (hour % 12) + (half.toLowerCase().startsWith("p") ? 12 : 0);

  // The day it is there now, at that time. The clocks may change in between, so look twice.
  const day = new Date(now.getTime() + aheadOfUtc(start.zone, now) * 60_000);
  day.setUTCHours(hour, Number(minutes ?? 0), 0, 0);
  let at = day;
  for (let pass = 0; pass < 2; pass++) {
    at = new Date(day.getTime() - aheadOfUtc(start.zone, at) * 60_000);
  }
  const dayAt = (place: Place) =>
    Math.floor((at.getTime() / 60_000 + aheadOfUtc(place.zone, at)) / 1440);
  const later = dayAt(end) - dayAt(start);
  const days = { "1": ", the next day", "-1": ", the day before" }[String(later)] ?? "";
  const value = clock(at, end.zone, locale);
  return {
    kind: "time",
    asked: `${clock(at, start.zone, locale)} ${start.name || "here"}`.trim(),
    value,
    copy: value,
    note: `${end.name || "Your time"}${days}`,
    say: `That is ${clock(at, end.zone, "en-US")}${end.name ? ` in ${end.name}` : " here"}${days}.`,
  };
}
