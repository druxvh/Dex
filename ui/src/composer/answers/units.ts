import { measured, plain, read, said as spoken } from "./numbers";
import type { Answer, Moment } from "./types";

/** A unit: how it is written, how many of the first one it is, and what else people call it. */
type Unit = [symbol: string, size: number, names: string];

/** The first name of each is the one to show. */
const KINDS: Unit[][] = [
  [
    ["m", 1, "metres, metre, meters, meter"],
    ["km", 1000, "kilometres, kilometre, kilometers, kilometer, kms"],
    ["cm", 0.01, "centimetres, centimetre, centimeters, centimeter"],
    ["mm", 0.001, "millimetres, millimetre, millimeters, millimeter"],
    ["mi", 1609.344, "miles, mile"],
    ["yd", 0.9144, "yards, yard, yds"],
    ["ft", 0.3048, "feet, foot"],
    ["in", 0.0254, "inches, inch"],
    ["nmi", 1852, "nautical miles, nautical mile"],
  ],
  [
    ["kg", 1, "kilograms, kilogram, kilos, kilo, kgs"],
    ["g", 0.001, "grams, gram, gm, gms"],
    ["mg", 1e-6, "milligrams, milligram"],
    ["t", 1000, "tonnes, tonne, metric tons, metric ton"],
    ["lb", 0.45359237, "pounds, pound, lbs"],
    ["oz", 0.028349523125, "ounces, ounce"],
    ["st", 6.35029318, "stone, stones"],
  ],
  [
    ["L", 1, "litres, litre, liters, liter, l"],
    ["ml", 0.001, "millilitres, millilitre, milliliters, milliliter"],
    ["m³", 1000, "cubic metres, cubic metre, cubic meters, cubic meter, m3"],
    ["gal", 3.785411784, "gallons, gallon"],
    ["qt", 0.946352946, "quarts, quart"],
    ["pt", 0.473176473, "pints, pint"],
    ["cups", 0.2365882365, "cups, cup"],
    ["fl oz", 0.0295735295625, "fluid ounces, fluid ounce, floz"],
    ["tbsp", 0.01478676478125, "tablespoons, tablespoon"],
    ["tsp", 0.00492892159375, "teaspoons, teaspoon"],
  ],
  [
    ["m²", 1, "square metres, square metre, square meters, square meter, sqm, sq m, m2"],
    ["km²", 1e6, "square kilometres, square kilometre, square kilometers, sq km, km2"],
    ["cm²", 1e-4, "square centimetres, square centimeters, sq cm, cm2"],
    ["ha", 1e4, "hectares, hectare"],
    ["acres", 4046.8564224, "acres, acre, ac"],
    ["ft²", 0.09290304, "square feet, square foot, sqft, sq ft, ft2"],
    ["in²", 0.00064516, "square inches, square inch, sq in, in2"],
    ["mi²", 2589988.110336, "square miles, square mile, sq mi, mi2"],
  ],
  [
    ["km/h", 1 / 3.6, "kilometres per hour, kilometers per hour, kmh, kph, kmph"],
    ["mph", 0.44704, "miles per hour, mi/h"],
    ["m/s", 1, "metres per second, meters per second, mps"],
    ["kn", 0.514444444, "knots, knot, kts, kt"],
    ["ft/s", 0.3048, "feet per second, fps"],
  ],
  [
    ["bytes", 1, "bytes, byte, b"],
    ["KB", 1e3, "kilobytes, kilobyte"],
    ["MB", 1e6, "megabytes, megabyte"],
    ["GB", 1e9, "gigabytes, gigabyte"],
    ["TB", 1e12, "terabytes, terabyte"],
    ["KiB", 1024, "kibibytes, kibibyte"],
    ["MiB", 1024 ** 2, "mebibytes, mebibyte"],
    ["GiB", 1024 ** 3, "gibibytes, gibibyte"],
    ["bits", 1 / 8, "bits, bit"],
  ],
  [
    ["s", 1, "seconds, second, sec, secs"],
    ["ms", 0.001, "milliseconds, millisecond"],
    ["min", 60, "minutes, minute, mins"],
    ["h", 3600, "hours, hour, hr, hrs"],
    ["days", 86_400, "days, day, d"],
    ["weeks", 604_800, "weeks, week, wk, wks"],
    ["years", 31_557_600, "years, year, yr, yrs"],
  ],
  [
    ["kcal", 4184, "kilocalories, kilocalorie, calories, calorie, cal, cals"],
    ["kJ", 1000, "kilojoules, kilojoule"],
    ["J", 1, "joules, joule"],
    ["kWh", 3.6e6, "kilowatt hours, kilowatt hour"],
  ],
  [
    ["bar", 1e5, "bar, bars"],
    ["psi", 6894.757293168, "pounds per square inch, psi"],
    ["kPa", 1000, "kilopascals, kilopascal"],
    ["atm", 101_325, "atmospheres, atmosphere"],
    ["mmHg", 133.322387415, "millimetres of mercury, mmhg"],
  ],
];

/** Temperatures do not all begin at the same zero, so they go by way of Kelvin. */
const HEAT: { symbol: string; names: string; from: (k: number) => number; to: Convert }[] = [
  { symbol: "°C", names: "celsius, centigrade, c", from: (k) => k - 273.15, to: (c) => c + 273.15 },
  {
    symbol: "°F",
    names: "fahrenheit, f",
    from: (k) => ((k - 273.15) * 9) / 5 + 32,
    to: (f) => ((f - 32) * 5) / 9 + 273.15,
  },
  { symbol: "K", names: "kelvin, k", from: (k) => k, to: (k) => k },
];
type Convert = (value: number) => number;

/** A unit that somebody named. The same word can stand for several. */
type Found = {
  kind: number;
  symbol: string;
  name: string;
  /** The name for one of it. */
  one: string;
  from: Convert;
  to: Convert;
};

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

const same = (text: string) =>
  text
    .toLowerCase()
    .replace(/°|\bdegrees?\b|\bdeg\b/g, "")
    .replace(/²/g, "2")
    .replace(/³/g, "3")
    .replace(/\s+/g, " ")
    .trim();

const UNITS = (() => {
  const units = new Map<string, Found[]>();
  const add = (names: string[], found: Found) => {
    for (const name of new Set(names.map(same))) {
      units.set(name, [...(units.get(name) ?? []), found]);
    }
  };
  for (const [kind, all] of KINDS.entries()) {
    for (const [symbol, size, list] of all) {
      const names = list.split(", ");
      const [name = symbol, other = name] = names;
      // The shorter one, except of "miles per hour, mi/h".
      const one = name.includes(" per ") || name.length < other.length ? name : other;
      const [from, to] = [(value: number) => value / size, (value: number) => value * size];
      add([symbol, ...names], { kind, symbol, name, one, from, to });
    }
  }
  for (const { symbol, names, from, to } of HEAT) {
    const [name = symbol] = names.split(", ");
    const one = `degrees ${capital(name)}`;
    add([symbol, ...names.split(", ")], { kind: -1, symbol, name, one, from, to });
  }
  return units;
})();

const NUMBER = String.raw`([-+−]?(?:\d[\d.,]*|[.,]\d+)(?:e[-+]?\d+)?)`;
const INTO = String.raw`\s+(?:in|to|into|as|is how many|equals how many)\s+`;
const DIRECT = new RegExp(`^${NUMBER}\\s*([^\\d\\s].*?)${INTO}(.+)$`, "i");
/** "How many miles are in 10 km" */
const HOW_MANY = new RegExp(
  `^how many (.+?) (?:is|are|are in|are there in|in|does|do)\\s+${NUMBER}\\s*([^\\d\\s].*?)(?: have)?$`,
  "i",
);
/** 5'11", 5 ft 11 in, 5 feet 11 */
const TALL = new RegExp(
  `^(\\d+)\\s*(?:'|’|ft|feet|foot)\\s*(\\d+(?:\\.\\d+)?)\\s*(?:"|”|''|in|inch|inches)?${INTO}(.+)$`,
  "i",
);

/** Converts "10 km in miles", "72 f to c", "how many cups are in 2 litres" and "5'11 in cm". */
export function unit(text: string, moment: Moment): Answer | null {
  const said = text.trim().replace(/^convert\s+/i, "");
  if (said.length > 80) return null;
  const tall = TALL.exec(said);
  if (tall) {
    const [, feet = "", inches = "", into = ""] = tall;
    const asked = `${feet} ft ${inches} in`;
    return convert((Number(feet) * 12 + Number(inches)) * 0.0254, "m", into, moment, asked);
  }
  const direct = DIRECT.exec(said);
  const asked = HOW_MANY.exec(said);
  const [number, from, into] = direct
    ? [direct[1], direct[2], direct[3]]
    : [asked?.[2], asked?.[3], asked?.[1]];
  const value = number && read(number);
  if (typeof value !== "number" || !from || !into) return null;
  return convert(value, from, into, moment);
}

function convert(
  value: number,
  from: string,
  into: string,
  { locale }: Moment,
  asked?: string,
): Answer | null {
  const targets = UNITS.get(same(into)) ?? [];
  for (const start of UNITS.get(same(from)) ?? []) {
    const end = targets.find(({ kind }) => kind === start.kind);
    if (!end) continue;
    const result = end.from(start.to(value));
    const write = (amount: number, symbol: string) =>
      `${measured(amount, locale)}${symbol.startsWith("°") ? "" : " "}${symbol}`;
    const speak = (amount: number, { kind, name, one }: Found) =>
      `${spoken(amount)} ${kind < 0 || Math.abs(amount) === 1 ? one : name}`;
    return {
      kind: "unit",
      asked: asked ?? write(value, start.symbol),
      value: write(result, end.symbol),
      copy: plain(Number(result.toPrecision(10))),
      note: asked ? `In ${end.name}` : `${capital(start.name)} in ${end.name}`,
      say: `${asked ? "That" : speak(value, start)} is ${speak(result, end)}.`,
    };
  }
  return null;
}
