/**
 * Works out expressions such as "2(3+4)^2 / 7" without `eval`, which would run whatever is typed.
 *
 * Percent works as on a pocket calculator. On its own, or after × and ÷, "50%" is 0.5. After + and −
 * it is a part of what is on the left, so "200 + 10%" is 220. With a number behind it, as in
 * "7 % 3", it is the remainder. Angles are in degrees.
 */

type Sign = "+" | "-" | "*" | "/" | "%" | "^" | "!";
type Token =
  | { type: "number"; value: number }
  | { type: "name"; value: string }
  | { type: "sign"; value: Sign }
  | { type: "(" | ")" | "," };

const CONSTANTS = new Map([
  ["pi", Math.PI],
  ["e", Math.E],
  ["tau", Math.PI * 2],
]);

const radians = (degrees: number) => (degrees * Math.PI) / 180;
const degrees = (angle: number) => (angle * 180) / Math.PI;
/** The sine of 180° is not quite 0 in floating point. */
const clean = (value: number) => (Math.abs(value) < 1e-14 ? 0 : value);

const FUNCTIONS = new Map<string, (...of: number[]) => number>([
  ["sin", (x = 0) => clean(Math.sin(radians(x)))],
  ["cos", (x = 0) => clean(Math.cos(radians(x)))],
  ["tan", (x = 0) => clean(Math.tan(radians(x)))],
  ["asin", (x = 0) => degrees(Math.asin(x))],
  ["acos", (x = 0) => degrees(Math.acos(x))],
  ["atan", (x = 0) => degrees(Math.atan(x))],
  ["sqrt", (x = 0) => Math.sqrt(x)],
  ["cbrt", (x = 0) => Math.cbrt(x)],
  ["abs", (x = 0) => Math.abs(x)],
  ["ln", (x = 0) => Math.log(x)],
  ["log", (x = 0) => Math.log10(x)],
  ["log2", (x = 0) => Math.log2(x)],
  ["exp", (x = 0) => Math.exp(x)],
  ["floor", (x = 0) => Math.floor(x)],
  ["ceil", (x = 0) => Math.ceil(x)],
  ["round", (x = 0, digits = 0) => Math.round(x * 10 ** digits) / 10 ** digits],
  ["min", (...of) => Math.min(...of)],
  ["max", (...of) => Math.max(...of)],
]);

export const isFunction = (name: string) => FUNCTIONS.has(name.toLowerCase());

/** Splits an expression, or returns null if something in it is no part of one. */
function split(text: string): Token[] | null {
  const source = text
    .replace(/×/g, "*")
    .replace(/÷/g, "/")
    .replace(/[−–—]/g, "-")
    .replace(/π/g, " pi ")
    .replace(/√/g, " sqrt ")
    .replace(/\*\*/g, "^");
  const tokens: Token[] = [];
  let at = 0;
  while (at < source.length) {
    const rest = source.slice(at);
    const space = /^\s+/.exec(rest);
    const number = /^(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?/i.exec(rest);
    const name = /^[a-z][a-z0-9]*/i.exec(rest);
    const first = rest.charAt(0);
    if (space) at += space[0].length;
    else if (number) {
      tokens.push({ type: "number", value: Number(number[0]) });
      at += number[0].length;
    } else if (name) {
      tokens.push({ type: "name", value: name[0].toLowerCase() });
      at += name[0].length;
    } else if (first === "(" || first === ")" || first === ",") {
      tokens.push({ type: first });
      at += 1;
    } else if ("+-*/%^!".includes(first)) {
      tokens.push({ type: "sign", value: first as Sign });
      at += 1;
    } else return null;
  }
  return tokens;
}

/** Not something people read: it only leads out of the middle of an expression. */
class NoSum extends Error {}

/** Returns the result, or null if this is no complete expression or has no result. */
export function evaluate(text: string): number | null {
  const tokens = split(text);
  if (!tokens || tokens.length === 0) return null;
  try {
    const reader = new Reader(tokens);
    const value = reader.sum();
    return reader.isDone() && !Number.isNaN(value) ? value : null;
  } catch (error) {
    if (error instanceof NoSum || error instanceof RangeError) return null;
    throw error;
  }
}

/** Reads an expression from the left. Each method knows one level of what binds stronger. */
class Reader {
  readonly #tokens: Token[];
  #at = 0;
  /** What `product` has just read was nothing but a percentage. */
  #isPercent = false;

  constructor(tokens: Token[]) {
    this.#tokens = tokens;
  }

  isDone = () => this.#at >= this.#tokens.length;

  /** Goes past one of these signs, if one is next. */
  #sign(...signs: Sign[]): Sign | null {
    const next = this.#tokens[this.#at];
    if (next?.type !== "sign" || !signs.includes(next.value)) return null;
    this.#at += 1;
    return next.value;
  }

  #pass(type: "(" | ")" | ","): boolean {
    if (this.#tokens[this.#at]?.type !== type) return false;
    this.#at += 1;
    return true;
  }

  /** Whether a value begins here, or right after what is here. */
  #begins(after = 0): boolean {
    const type = this.#tokens[this.#at + after]?.type;
    return type === "number" || type === "name" || type === "(";
  }

  sum(): number {
    let left = this.#product();
    // "10% + 5%" is 0.15: there is nothing yet that the second could be a part of.
    let onlyPercents = this.#isPercent;
    for (let sign = this.#sign("+", "-"); sign; sign = this.#sign("+", "-")) {
      let right = this.#product();
      if (this.#isPercent && !onlyPercents) right *= left;
      onlyPercents &&= this.#isPercent;
      left = sign === "+" ? left + right : left - right;
    }
    return left;
  }

  #product(): number {
    let value = this.#signed();
    let steps = 0;
    let percents = 0;
    for (;;) {
      if (this.#sign("*")) value *= this.#signed();
      else if (this.#sign("/")) value /= this.#divisor();
      else if (this.#sign("%")) {
        if (this.#begins()) value %= this.#divisor();
        else {
          value /= 100;
          percents += 1;
        }
      } else if (this.#begins() && this.#tokens[this.#at]?.type !== "number") {
        value *= this.#signed(); // "2(3+4)" and "2 pi"
      } else {
        this.#isPercent = steps === 1 && percents === 1;
        return value;
      }
      steps += 1;
    }
  }

  #divisor(): number {
    const value = this.#signed();
    if (value === 0) throw new NoSum();
    return value;
  }

  #signed(): number {
    const sign = this.#sign("+", "-");
    if (sign) return sign === "-" ? -this.#signed() : this.#signed();
    const base = this.#counted();
    // From the right: 2^3^2 is 2^9.
    return this.#sign("^") ? base ** this.#signed() : base;
  }

  #counted(): number {
    let value = this.#value();
    while (this.#sign("!")) value = factorial(value);
    return value;
  }

  #value(): number {
    const token = this.#tokens[this.#at];
    this.#at += 1;
    if (token?.type === "number") return token.value;
    if (token?.type === "(") {
      const value = this.sum();
      if (!this.#pass(")")) throw new NoSum();
      return value;
    }
    if (token?.type !== "name") throw new NoSum();
    const work = FUNCTIONS.get(token.value);
    if (work && this.#pass("(")) {
      const of = [this.sum()];
      while (this.#pass(",")) of.push(this.sum());
      if (!this.#pass(")")) throw new NoSum();
      return work(...of);
    }
    if (work && this.#begins()) return work(this.#signed()); // "sqrt 16"
    const constant = CONSTANTS.get(token.value);
    if (constant === undefined) throw new NoSum();
    return constant;
  }
}

function factorial(of: number): number {
  if (!Number.isInteger(of) || of < 0 || of > 170) throw new NoSum();
  let value = 1;
  for (let factor = 2; factor <= of; factor++) value *= factor;
  return value;
}
