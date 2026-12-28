import { measured, plain, read } from "./numbers";
import { SCALES } from "./numerals";
import shipped from "./rates.json";
import { sum } from "./sums";
import type { Answer, Moment } from "./types";

/** What one US dollar buys, by the code of the currency, and which day that is from. */
export type Rates = ReadonlyMap<string, { rate: number; day: string }>;

/** For whoever is offline, and until there are newer ones. They came with Dex. */
export const SHIPPED: Rates = new Map(
  Object.entries(shipped.rates).map(([code, rate]) => [code, { rate, day: shipped.day }]),
);

/** Where the rates come from: https://frankfurter.dev. One table answers every question, so nobody
 * learns what is asked. */
export const RATES_URL = "https://api.frankfurter.dev/v2/rates?base=USD";

/** Reads what that address sends. Returns null unless all that people ask for is in it. */
export function readRates(rows: unknown): Rates | null {
  if (!Array.isArray(rows)) return null;
  const rates = new Map<string, { rate: number; day: string }>();
  for (const row of rows as Record<string, unknown>[]) {
    const { quote, rate, date } = row ?? {};
    if (typeof quote !== "string" || !/^[A-Z]{3,5}$/.test(quote)) continue;
    if (typeof rate !== "number" || !Number.isFinite(rate) || rate <= 0) continue;
    if (typeof date !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(date)) continue;
    rates.set(quote, { rate, day: date });
  }
  return CURRENCIES.every(([code]) => rates.has(code)) ? rates : null;
}

/**
 * The currencies that are traded most, that first. A name that several of them share means the
 * first, unless it is what the user pays with: a "dollar" is Canadian in Canada.
 */
const CURRENCIES: [code: string, places: string, shared: string, names: string][] = [
  ["USD", "us|u.s.|american|united states", "dollar|dollars|buck|bucks|$", "us$|greenback"],
  ["EUR", "", "", "euro|euros|€"],
  ["JPY", "japanese", "yen|yens|¥", ""],
  ["GBP", "british|uk|english", "pound|pounds|£", "quid|sterling|pound sterling|pounds sterling"],
  ["CNY", "chinese", "yuan|yuans|renminbi|kuai|¥", "rmb|cn¥"],
  ["CHF", "swiss", "franc|francs", "sfr"],
  ["AUD", "australian|aussie", "dollar|dollars|buck|bucks|$", "a$|au$"],
  ["CAD", "canadian", "dollar|dollars|buck|bucks|$", "c$|ca$|loonie|loonies"],
  ["HKD", "hong kong|hk", "dollar|dollars|$", "hk$"],
  ["SGD", "singapore|singaporean", "dollar|dollars|$", "s$"],
  ["INR", "indian", "rupee|rupees|rs|₨", "₹"],
  ["KRW", "korean|south korean", "won|wons|₩", ""],
  ["SEK", "swedish", "krona|kronas|crown|crowns|kr", "kronor"],
  ["MXN", "mexican", "peso|pesos|$", "mx$"],
  ["NZD", "new zealand|nz", "dollar|dollars|buck|bucks|$", "nz$"],
  ["NOK", "norwegian", "krone|krones|kroner|crown|crowns|kr", ""],
  ["TWD", "taiwan|taiwanese|new taiwan", "dollar|dollars|$", "nt$"],
  ["BRL", "brazilian", "real|reals|reais", "r$"],
  ["ZAR", "south african", "rand|rands", ""],
  ["PLN", "polish", "zloty|zlotys|zloties|złoty", "zł"],
  ["DKK", "danish", "krone|krones|kroner|crown|crowns|kr", ""],
  ["IDR", "indonesian", "rupiah|rupiahs", "rp"],
  ["TRY", "turkish", "lira|liras", "₺"],
  ["THB", "thai", "baht|bahts", "฿"],
  ["ILS", "israeli|new israeli", "shekel|shekels", "₪|nis"],
  ["HUF", "hungarian", "forint|forints", ""],
  ["CZK", "czech", "koruna|korunas|koruny|crown|crowns", "kč"],
  ["CLP", "chilean", "peso|pesos|$", ""],
  ["PHP", "philippine|filipino", "peso|pesos|piso|₱", ""],
  ["COP", "colombian", "peso|pesos|$", ""],
  ["MYR", "malaysian", "ringgit|ringgits", "rm"],
  ["AED", "uae|emirati|dubai", "dirham|dirhams", "dhs"],
  ["SAR", "saudi", "riyal|riyals|rial|rials", ""],
  ["RON", "romanian", "leu|lei", ""],
  ["PEN", "peruvian", "sol|soles", ""],
  ["RUB", "russian", "ruble|rubles|rouble|roubles", "₽"],
  ["VND", "vietnamese", "dong|dongs", "₫"],
  ["PKR", "pakistani", "rupee|rupees|rs|₨", ""],
  ["BDT", "bangladeshi", "taka|takas", "৳"],
  ["NGN", "nigerian", "naira|nairas", "₦"],
  ["BTC", "", "", "bitcoin|bitcoins|₿"],
  ["ETH", "", "", "ether|ethereum"],
];
/** No currency of a country, so nobody has written down how to write them. */
const COINS = new Set(["BTC", "ETH"]);
/** Codes that are words as well. On their own they are no currency. */
const WORDS = new Set(
  "all bam bob cad cop cup gel kid lak mad mop nad pen php ron sar sos top try won".split(" "),
);

/** What people pay with, by the country in the settings of their system. */
const REGIONS: Record<string, string> = {
  US: "USD",
  GB: "GBP",
  JP: "JPY",
  CN: "CNY",
  CH: "CHF",
  LI: "CHF",
  AU: "AUD",
  CA: "CAD",
  HK: "HKD",
  SG: "SGD",
  IN: "INR",
  KR: "KRW",
  SE: "SEK",
  MX: "MXN",
  NZ: "NZD",
  NO: "NOK",
  TW: "TWD",
  BR: "BRL",
  ZA: "ZAR",
  PL: "PLN",
  DK: "DKK",
  ID: "IDR",
  TR: "TRY",
  TH: "THB",
  IL: "ILS",
  HU: "HUF",
  CZ: "CZK",
  CL: "CLP",
  PH: "PHP",
  CO: "COP",
  MY: "MYR",
  AE: "AED",
  SA: "SAR",
  RO: "RON",
  PE: "PEN",
  RU: "RUB",
  VN: "VND",
  PK: "PKR",
  BD: "BDT",
  NG: "NGN",
  AR: "ARS",
  EG: "EGP",
  KE: "KES",
  LK: "LKR",
  NP: "NPR",
  UA: "UAH",
  QA: "QAR",
  KW: "KWD",
  ...Object.fromEntries(
    "AT BE BG CY DE EE ES FI FR GR HR IE IT LT LU LV MT NL PT SI SK"
      .split(" ")
      .map((country) => [country, "EUR"]),
  ),
};

/** Returns what the user pays with, or null if that cannot be told. */
export function ownCurrency(locale?: string): string | null {
  const { locale: used } = new Intl.NumberFormat(locale).resolvedOptions();
  return REGIONS[new Intl.Locale(used).maximize().region ?? ""] ?? null;
}

/** Every name, and the currencies that go by it, the most likely first. */
let known: Map<string, string[]> | undefined;

function names(): Map<string, string[]> {
  if (known) return known;
  known = new Map();
  const add = (name: string, code: string) => {
    if (name === "") return;
    const codes = known?.get(name);
    if (!codes) known?.set(name, [code]);
    else if (!codes.includes(code)) codes.push(code);
  };
  for (const [code, places, shared, own] of CURRENCIES) {
    for (const name of [...own.split("|"), ...shared.split("|")]) add(name, code);
    for (const place of places.split("|")) {
      for (const name of shared.split("|")) add(`${place} ${name}`.trim(), code);
    }
  }
  // The rest of the world goes by its full name: "Kenyan shillings".
  const described = new Intl.DisplayNames("en", { type: "currency" });
  for (const code of SHIPPED.keys()) {
    const name = COINS.has(code) ? "" : (described.of(code) ?? "").toLowerCase();
    add(name, code);
    add(name && `${name}s`, code);
  }
  return known;
}

/** Finds the currency that somebody names: "bucks", "Indian rupees", "INR" or "₹". */
function codeOf(text: string, { rates = SHIPPED, currency }: Moment): string | null {
  const said = text
    .toLowerCase()
    .replace(/\s+/g, " ")
    .trim()
    .replace(/^the /, "")
    .replace(/\.$/, "");
  if (/^[a-z]{3}$/.test(said) && rates.has(said.toUpperCase())) return said.toUpperCase();
  const codes = names().get(said) ?? [];
  return (currency && codes.includes(currency) ? currency : codes[0]) ?? null;
}

const NUMBER = String.raw`[-+−]?(?:\d[\d.,]*|[.,]\d+)`;
const SHORT: [string, number][] = [
  ["k", 1e3],
  ["grand", 1e3],
  ["m", 1e6],
  ["mn", 1e6],
  ["bn", 1e9],
  ["cr", 1e7],
];
const TIMES = new Map([...SCALES, ...SHORT]);
/** "$100", "100 dollars", "USD 2.5 million", "$100 Canadian" */
const AMOUNT = new RegExp(`^([^\\d.,+−-]*?)\\s*(${NUMBER})\\s*(.*)$`);

type Amount = { value: number; code: string };

/** Reads an amount of money. A currency alone is one of it. */
function amountOf(text: string, moment: Moment): Amount | null {
  const said = text
    .trim()
    .replace(/^(?:an?|one) (?=\D)/i, "")
    .replace(/^([a-z]{2,3})\.\s*(?=\d)/i, "$1 "); // "Rs. 500"
  const [, before = "", number, after = ""] = AMOUNT.exec(said) ?? [];
  if (number === undefined) {
    const code = codeOf(said, moment);
    return code ? { value: 1, code } : null;
  }
  const value = read(number);
  if (value === null) return null;
  const [, word = "", rest = ""] = /^([a-z]*)\.?(?:\s+of)?\s*(.*)$/i.exec(after) ?? [];
  const times = TIMES.get(word.toLowerCase());
  // "100 mn" is a number, and "100 cr" as well unless crowns are meant.
  for (const [factor, unit] of [
    [times, rest],
    [1, after],
  ] as const) {
    if (!factor) continue;
    const code =
      before.trim() === "" || unit === ""
        ? codeOf(before.trim() || unit, moment)
        : // "$100 Canadian" and "$100 USD" say it twice. "Open 5 euros" does not.
          codeOf(before, moment) && (codeOf(`${unit} ${before}`, moment) ?? codeOf(unit, moment));
    if (code) return { value: value * factor, code };
  }
  return null;
}

/** "20% off $80" and "$80 + $15". The sum itself says which money it is. */
function sumOf(text: string, moment: Moment): Amount | null {
  const signs = new Set(text.match(/[$€£¥₹]/g));
  const [sign] = signs;
  const code = signs.size === 1 && sign ? codeOf(sign, moment) : null;
  const total = code && sum(text, moment);
  return total ? { value: Number(total.copy), code } : null;
}

const HOW_MANY =
  /^how (?:many|much) (.+?) (?:are there in|are in|is in|is|are|in|for|do i get for|will i get for|can i get for|equals?) (.+?)(?: worth)?$/i;
const BETWEEN = /^(.+)\s+(?:in|to|into|as|vs|versus|against)\s+(.+)$/i;
const CODES = /^([a-z]{3})\s*[/-]?\s*([a-z]{3})$/i;
const RATE = /\s+(?:(?:exchange|conversion) )?rate(?:s)?(?: today| now| right now)?$/i;
const RATE_OF = /^(?:exchange )?rate (?:of|for) /i;

/** Converts "100 dollars in rupees", "how many yen is €5", "usd to inr" and "euro rate". */
export function money(text: string, moment: Moment): Answer | null {
  const said = text
    .trim()
    .replace(/^the (?=\S)/i, "")
    .replace(/^(?:convert|exchange|change|turn)\s+/i, "");
  if (said.length > 80) return null;
  const isRate = RATE.test(said) || RATE_OF.test(said);
  const pair = said.replace(RATE, "").replace(RATE_OF, "");
  const [asked, between, codes] = [HOW_MANY.exec(pair), BETWEEN.exec(pair), CODES.exec(pair)];
  const parts = asked
    ? [asked[2], asked[1]]
    : between
      ? [between[1], between[2]]
      : codes
        ? [codes[1], codes[2]]
        : null;
  if (parts) {
    const [left = "", right = ""] = parts;
    // "Try to all" is a sentence.
    const isWords = [left, right].every((part) => WORDS.has(part.toLowerCase()));
    const from = isWords ? null : (amountOf(left, moment) ?? sumOf(left, moment));
    const into = codeOf(right.replace(/^(?:an?|one) /i, ""), moment);
    return from && into ? convert(from, into, moment) : null;
  }
  // Without another one, it is what the user pays with. "5 pounds" can be a weight.
  const from = amountOf(pair, moment);
  const isClear = isRate || (/\d/.test(pair) && !/\d\s*(?:pounds?|cups?)$/i.test(pair));
  const own = moment.currency;
  return from && own && isClear ? convert(from, own, moment) : null;
}

function convert({ value, code }: Amount, into: string, moment: Moment): Answer | null {
  const { rates = SHIPPED, locale } = moment;
  const [from, to] = [rates.get(code), rates.get(into)];
  if (!from || !to || code === into) return null;
  const rate = to.rate / from.rate;
  const result = value * rate;
  if (!Number.isFinite(result)) return null;
  // Not all of them are from the same day.
  const [day = to.day] = [from.day, to.day].sort();
  return {
    kind: "money",
    asked: called(value, code, locale),
    value: written(result, into, locale),
    copy: plain(rounded(result, into)),
    note: `1 ${code} = ${measured(rate, locale)} ${into}, ${dayOf(day, moment)}`,
    details: [{ label: `1 ${into}`, value: written(1 / rate, code, locale) }],
    say: `${called(value, code, "en-US")} is about ${called(result, into, "en-US")}.`,
  };
}

/** How many digits an amount has after the point. A yen has none, but less than a hundred of them
 * do, because the hundredth part of a price is a lot. */
function places(size: number, code: string): number {
  if (COINS.has(code)) return 6;
  const style = { style: "currency", currency: code } as const;
  const { maximumFractionDigits = 2 } = new Intl.NumberFormat("en", style).resolvedOptions();
  return size < 100 ? Math.max(maximumFractionDigits, 2) : maximumFractionDigits;
}

const isSmall = (value: number) => value !== 0 && Math.abs(value) < 1;

const rounded = (value: number, code: string) =>
  Number(isSmall(value) ? value.toPrecision(4) : value.toFixed(places(Math.abs(value), code)));

function digits(value: number, code: string): Intl.NumberFormatOptions {
  if (isSmall(value)) return { maximumSignificantDigits: 4 };
  const most = places(Math.abs(value), code);
  const isWhole = Number.isInteger(rounded(value, code));
  return {
    minimumFractionDigits: isWhole ? 0 : Math.min(most, 2),
    maximumFractionDigits: most,
  };
}

/** ₹9,283.46 */
function written(value: number, code: string, locale: string | undefined): string {
  const options = digits(value, code);
  if (COINS.has(code)) return `${new Intl.NumberFormat(locale, options).format(value)} ${code}`;
  const style = { style: "currency", currency: code, currencyDisplay: "narrowSymbol" } as const;
  return new Intl.NumberFormat(locale, { ...style, ...options }).format(value);
}

/** 9,283.46 Indian rupees */
function called(value: number, code: string, locale: string | undefined): string {
  const options = digits(value, code);
  if (COINS.has(code)) {
    const name = code === "BTC" ? "bitcoin" : "ether";
    return `${new Intl.NumberFormat(locale, options).format(value)} ${name}`;
  }
  const style = { style: "currency", currency: code, currencyDisplay: "name" } as const;
  return new Intl.NumberFormat(locale, { ...style, ...options }).format(value);
}

/** "28 Dec", with the year if it is another one. */
function dayOf(day: string, { now, locale }: Moment): string {
  const isThisYear = day.startsWith(String(now.getUTCFullYear()));
  return new Intl.DateTimeFormat(locale, {
    day: "numeric",
    month: "short",
    ...(isThisYear ? {} : { year: "numeric" }),
    timeZone: "UTC",
  }).format(new Date(`${day}T00:00:00Z`));
}
