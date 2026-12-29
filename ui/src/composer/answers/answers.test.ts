import { describe, expect, it } from "vitest";
import { type AnswerKind, answer, type Moment } from ".";
import { evaluate } from "./calc";
import { money, ownCurrency, readRates } from "./money";
import { read } from "./numbers";
import { withDigits } from "./numerals";

/** Tuesday, 17 November 2026, noon in Greenwich and half past five in India. */
const moment: Moment = {
  now: new Date("2026-11-17T12:00:00Z"),
  locale: "en-US",
  zone: "Asia/Kolkata",
};
const ask = (text: string) => answer(text, moment);
const values = (cases: Record<string, string>) => {
  for (const [text, value] of Object.entries(cases)) expect(ask(text)?.value, text).toBe(value);
};

describe("sums", () => {
  it("are worked out the way people write and say them", () => {
    values({
      "12*(3+4)/2": "42",
      "sqrt(144)": "12",
      "square root of 144": "12",
      "2^10": "1,024",
      "2+2=": "4",
      "0.1+0.2": "0.3",
      "100/8": "12.5",
      "6 × 7": "42",
      "47 times 19": "893",
      "What is 47 x 19?": "893",
      "Hey Dex, what's 1,250 plus 250?": "1,500",
      "5 squared": "25",
      "7 % 3": "1",
      "12,50,000 / 2": "625,000",
      "-3 + 1": "−2",
      "5!": "120",
      "3!+5!": "126",
      "what is 47 x 19!?": "893",
      "0x10 + 0x20": "48",
      "0 x 5": "0",
    });
  });

  it("know percentages and money", () => {
    values({
      "15% of 240": "36",
      "what is 15 percent of 80": "12",
      "20% off 80": "64",
      "240 + 15%": "276",
      "₹1,200 + 18%": "₹1,416",
      "$80 / 3": "$26.67",
      "20% off $80": "$64",
    });
    expect(ask("$80 / 3")?.copy).toBe("26.67");
  });

  it("have no answer if there is none", () => {
    for (const text of ["1/0", "2+", "sqrt(", "(1+2", "5 +* 3", "foo(2)"]) {
      expect(ask(text), text).toBeNull();
    }
  });

  it("never run what is typed", () => {
    for (const text of ["alert(1)", "constructor(1)", "__proto__ + 1", "toString(1)"]) {
      expect(evaluate(text), text).toBeNull();
    }
  });
});

it("reads numbers from everywhere", () => {
  const cases = { "1,250.5": 1250.5, "1.250,5": 1250.5, "1 250": 1250, "3,5": 3.5, "2e3": 2000 };
  for (const [text, value] of Object.entries(cases)) expect(read(text), text).toBe(value);
  for (const text of ["", "1.2.3", "12abc", "1,2,3"]) expect(read(text), text).toBeNull();
});

describe("units", () => {
  it("are converted", () => {
    values({
      "10 km in miles": "6.2137 mi",
      "10km to mi": "6.2137 mi",
      "convert 72 f to c": "22.2222°C",
      "0 °C in F": "32°F",
      "3 cups in ml": "709.7647 ml",
      "1,000 ft to m": "304.8 m",
      "2 hours in minutes": "120 min",
      "1 gb in mb": "1,000 MB",
      "5 in in cm": "12.7 cm",
      "how many miles are in 10 km?": "6.2137 mi",
      "5'11 in cm": "180.34 cm",
      "5 ft 11 in to m": "1.8034 m",
      "500 kcal in kJ": "2,092 kJ",
    });
    expect(ask("10 km in miles")).toMatchObject({
      asked: "10 km",
      copy: "6.213711922",
      note: "Kilometres in miles",
    });
  });

  it("have to measure the same thing", () => {
    for (const text of ["10 km in kg", "10 flurbs in miles", "10 km"]) {
      expect(ask(text), text).toBeNull();
    }
  });
});

describe("money", () => {
  /** A dollar is 80 rupees and half a euro, and two of them are a pound. */
  const rates = new Map(
    Object.entries({
      USD: 1,
      INR: 80,
      EUR: 0.5,
      GBP: 0.5,
      JPY: 160,
      CAD: 1.25,
      KES: 100,
      BTC: 1e-5,
    }).map(([code, rate]) => [code, { rate, day: code === "EUR" ? "2026-11-15" : "2026-11-17" }]),
  );
  const home = { ...moment, rates, currency: "INR" };
  const convert = (text: string, more = {}) => answer(text, { ...home, ...more })?.value;

  it("is converted the way people write and say it", () => {
    for (const [text, value] of Object.entries({
      "100 dollars in rupees": "₹8,000",
      "100 usd to inr": "₹8,000",
      "$100 in INR": "₹8,000",
      "what is $100 in Indian rupees?": "₹8,000",
      "How much is 100 US dollars in rupees?": "₹8,000",
      "Hey Dex, convert 100 bucks to rupees please": "₹8,000",
      "a hundred dollars in rupees": "₹8,000",
      "twenty five dollars into rupees": "₹2,000",
      "USD 100 to INR": "₹8,000",
      "100$ in ₹": "₹8,000",
      "$100 Canadian in rupees": "₹6,400",
      "100 canadian dollars in rupees": "₹6,400",
      "how many rupees is 100 dollars": "₹8,000",
      "how many rupees are in a dollar?": "₹80",
      "how much is a dollar in rupees": "₹80",
      "10k usd in eur": "€5,000",
      "1.5 million dollars in euros": "€750,000",
      "5 lakh rupees in dollars": "$6,250",
      "2 crore rupees to usd": "$250,000",
      "rs. 800 in dollars": "$10",
      "₹1 in $": "$0.0125",
      "1 rupee in yen": "¥2",
      "10 quid in euros": "€10",
      "10 pounds in rupees": "₹1,600",
      "20% off $80 in rupees": "₹5,120",
      "500 kenyan shillings in rupees": "₹400",
      "usd to inr": "₹80",
      "usd/inr": "₹80",
      "dollar to rupee": "₹80",
      "dollar to rupee rate": "₹80",
      "exchange rate of the euro": "₹160",
      "euro rate today": "₹160",
      "100 dollars": "₹8,000",
      "0.5 btc in usd": "$50,000",
      "$1000 in bitcoin": "0.01 BTC",
    })) {
      expect(convert(text), text).toBe(value);
    }
  });

  it("says what it took for what, and how old that is", () => {
    expect(answer("100 dollars in euros", home)).toMatchObject({
      kind: "money",
      asked: "100 US dollars",
      copy: "50",
      note: "1 USD = 0.5 EUR, Nov 15",
      details: [{ label: "1 EUR", value: "$2" }],
      say: "100 US dollars is about 50 euros.",
    });
  });

  it("is that of the user if it can be several", () => {
    expect(convert("80 rupees in dollars", { currency: "CAD" })).toBe("$1.25");
    expect(convert("80 rupees in dollars")).toBe("$1");
    expect([ownCurrency("en-IN"), ownCurrency("de"), ownCurrency("en-US")]).toEqual([
      "INR",
      "EUR",
      "USD",
    ]);
  });

  it("does not see money in everything", () => {
    for (const text of [
      "10 pounds in kg",
      "3 cups in ml",
      "5 pounds",
      "100 rupees",
      "try to all",
      "pay 100 dollars to Anna",
      "transfer 5 euros in cash",
      "100 dollars in flurbs",
      "open 5 euros",
      "how much is the fish",
    ]) {
      expect(answer(text, home)?.kind, text).not.toBe("money");
    }
    expect(money("100 usd to usd", home)).toBeNull();
  });

  it("only trusts rates that make sense", () => {
    const row = (quote: unknown, rate: unknown = 2, date: unknown = "2026-11-17") => ({
      quote,
      rate,
      date,
    });
    const codes =
      "USD EUR JPY GBP CNY CHF AUD CAD HKD SGD INR KRW SEK MXN NZD NOK TWD BRL ZAR PLN DKK IDR TRY THB " +
      "ILS HUF CZK CLP PHP COP MYR AED SAR RON PEN RUB VND PKR BDT NGN BTC ETH";
    const all = codes.split(" ").map((code) => row(code));
    expect(readRates(all)?.get("INR")).toEqual({ rate: 2, day: "2026-11-17" });
    const odd = [row("evil<b>"), row("AAA", -1), row("AAB", "2"), row("AAC", 1, "today"), null, 5];
    expect(readRates([...all, ...odd])?.size).toBe(all.length);
    for (const bad of [null, {}, "rates", [], all.slice(1), [...all.slice(1), row("USD", 0)]]) {
      expect(readRates(bad)).toBeNull();
    }
  });
});

it("reads numbers in words", () => {
  for (const [text, digits] of Object.entries({
    "two plus two": "2 plus 2",
    "twenty five percent of eighty": "25 percent of 80",
    "twenty-five": "25",
    "a hundred and ten": "110",
    "one hundred and twenty three thousand four hundred and fifty six": "123456",
    "3 million": "3000000",
    "1.5 lakh": "150000",
    "three point one four": "3.14",
    zero: "0",
    "two three": "2 3",
    "nineteen eighty": "19 80",
    "a mile": "a mile",
    "and and": "and and",
    "5 and 6": "5 and 6",
    "one and two": "1 and 2",
    "2026-12-25": "2026-12-25",
    "": "",
  })) {
    expect(withDigits(text), text).toBe(digits);
  }
  values({
    "What is forty seven times nineteen?": "893",
    "five feet eleven inches in cm": "180.34 cm",
    "ten kilometers in miles": "6.2137 mi",
  });
});

it("knows the words around a question that is spoken", () => {
  values({
    "What's 18% GST on 1200?": "216",
    "20% tip on $80": "$16",
    "split 120 between 4 people": "30",
    "tell me the time": "5:30 PM",
    "when is christmas": "Friday, December 25, 2026",
  });
  expect(ask("20% tip on $80")?.note).toBe("$96 in total");
  expect(ask("toss a coin please")?.value).toMatch(/^(?:Heads|Tails)$/);
  expect(Number(ask("Roll two dice.")?.value)).toBeGreaterThan(1);
  expect(Number(ask("pick a number between 1 and 10")?.value)).toBeGreaterThan(0);
  expect(ask("Generate a strong password with 24 characters")?.value).toHaveLength(24);
});

it("can be said aloud", () => {
  for (const [text, say] of Object.entries({
    "47 x 19": "That is 893.",
    "5 - 12": "That is minus 7.",
    "10 / 3": "That is about 3.33.",
    "$80 / 3": "That is $26.67.",
    "18% gst on 1200": "That is 216, and 1,416 in total.",
    "10 km in miles": "10 kilometres is about 6.21 miles.",
    "1 mile in km": "1 mile is about 1.61 kilometres.",
    "72 f in c": "72 degrees Fahrenheit is about 22.22 degrees Celsius.",
    "5'11 in cm": "That is 180.34 centimetres.",
    "days until dec 25": "That is 38 days.",
    today: "Today is Tuesday, November 17, 2026.",
    "time in tokyo": "It is 9:00 PM in Tokyo.",
    "3pm in tokyo": "That is 6:30 PM in Tokyo.",
  })) {
    expect(ask(text)?.say, text).toBe(say);
  }
  // Nobody should have to listen to a password, least of all somebody else.
  for (const text of ["password 20", "uuid", "#ff8800", "base64 hello"]) {
    expect(ask(text)?.say, text).toBeUndefined();
  }
});

describe("dates", () => {
  it("are counted and moved", () => {
    values({
      "days until dec 25": "38 days",
      "how many days until christmas?": "38 days",
      "how long until 2026-12-25": "38 days",
      "weeks until dec 25": "5.4 weeks",
      "days since 3 march": "259 days",
      "days between jan 5 and mar 3": "57 days",
      "today + 45 days": "Fri, Jan 1, 2027",
      "3 weeks from now": "Tue, Dec 8, 2026",
      "2 days ago": "Sun, Nov 15, 2026",
      "31 jan 2027 + 1 month": "Sun, Feb 28, 2027",
      "what day is 25 december": "Friday, December 25, 2026",
      "days until friday": "3 days",
      "days since friday": "4 days",
    });
    expect(ask("days until dec 25")?.note).toBe("Fri, Dec 25, 2026, 5 weeks and 3 days");
    expect(ask("tomorrow")).toMatchObject({ value: "Wed, Nov 18, 2026", note: "Week 47" });
    expect(ask("what day is it?")).toMatchObject({ note: "Week 47, day 321" });
    expect(ask("days until feb 29")?.note).toContain("2028");
  });

  it("can be long ago", () => {
    expect(ask("2000 years ago")?.details?.[0]?.value).toBe("0026-11-17");
    expect(ask("2000 years ago")?.value).toContain("26");
    expect(ask("2000 years ago")?.value).not.toContain("1926");
    expect(ask("2000 years ago")?.note).toBe("730485 days ago");
  });

  it("are the last ones if somebody asks what was", () => {
    values({
      "what day was halloween": "Saturday, October 31, 2026",
      "what day is halloween": "Sunday, October 31, 2027",
    });
  });

  it("are no words that JavaScript has for itself", () => {
    for (const word of ["constructor", "__proto__", "toString"]) {
      expect(ask(`days until ${word}`), word).toBeNull();
      expect(ask(`what day is ${word}`), word).toBeNull();
    }
  });

  it("are those of the user, not of Greenwich", () => {
    const late = { ...moment, now: new Date("2026-11-17T20:00:00Z") };
    expect(answer("today", late)?.value).toBe("Wednesday, November 18, 2026");
  });
});

describe("times", () => {
  it("are told for anywhere", () => {
    values({
      "time in tokyo": "9:00 PM",
      "what time is it in New York?": "7:00 AM",
      "sf time": "4:00 AM",
      time: "5:30 PM",
      "time in são paulo": "9:00 AM",
    });
    expect(ask("time in tokyo")?.note).toBe("Tue, Nov 17, 3 h 30 min ahead");
  });

  it("are moved between places", () => {
    values({
      "3pm in tokyo": "6:30 PM",
      "3pm tokyo time": "11:30 AM",
      "3pm london in new york": "10:00 AM",
      "15:00 utc to ist": "8:30 PM",
      "9pm sf in tokyo": "2:00 PM",
    });
    expect(ask("3pm in tokyo")?.asked).toBe("3:00 PM here");
    expect(ask("9pm sf in tokyo")?.note).toBe("Tokyo, the next day");
  });

  it("need a place that exists", () => {
    for (const text of [
      "time in narnia",
      "time management",
      "the time machine",
      "25:00 utc in ist",
    ]) {
      expect(ask(text), text).toBeNull();
    }
  });
});

it("shows colours, and writes them in every way", () => {
  expect(ask("#ff8800")).toMatchObject({ value: "#FF8800", swatch: "rgb(255 136 0)" });
  expect(ask("#ff8800")?.details?.map(({ value }) => value)).toEqual([
    "rgb(255 136 0)",
    "hsl(32 100% 50%)",
    "oklch(0.744 0.181 56.5)",
  ]);
  for (const text of ["#f80", "rgb(255, 136, 0)", "hsl(32 100% 50%)"]) {
    expect(ask(text)?.copy, text).toBe("#ff8800");
  }
  for (const text of ["bad", "face", "#zzz", "#12", "rgb(1,2)", "rgb(a,b,c)"]) {
    expect(ask(text), text).toBeNull();
  }
});

it("leaves things to chance", () => {
  expect(ask("flip a coin")?.value).toMatch(/^(?:Heads|Tails)$/);
  expect(ask("password 24")?.value).toHaveLength(24);
  expect(new Set(Array.from({ length: 9 }, () => ask("uuid")?.value)).size).toBe(9);
  for (let time = 0; time < 40; time++) {
    const [roll, number] = [Number(ask("roll 2d6+3")?.value), Number(ask("random 5-8")?.value)];
    expect(roll >= 5 && roll <= 15 && number >= 5 && number <= 8).toBe(true);
    expect(["tea", "coffee"]).toContain(ask("pick one of tea or coffee")?.value);
  }
});

it("translates codes", () => {
  values({
    "base64 héllo ✓": "aMOpbGxvIOKckw==",
    "base64 decode aGVsbG8=": "hello",
    "url encode a b&c": "a%20b%26c",
    "base64 hello!": "aGVsbG8h",
    "url encode why?": "why%3F",
    "255 in hex?": "0xFF",
    "url decode a%20b": "a b",
    "255 in hex": "0xFF",
    "0xff to decimal": "255",
  });
  expect(ask("base64 decode ###")).toBeNull();
});

it("leaves requests to Dex", () => {
  for (const text of [
    "",
    "5",
    "2026",
    "hello",
    "open Safari",
    "open 2 tabs",
    "reply to 5 emails",
    "set the volume to 40%",
    "pick the first one or the second",
    "what is love",
    "what's the capital of France?",
    "covid-19",
    "2026-12-25",
    "555-1234",
    "1.2.3",
    "node.js",
    "search YouTube for lofi",
    "remind me in 3 days",
    "convert this file to pdf",
    "today is the day",
    "what is in the second window",
    "one",
    "two of them",
    "send twenty dollars to Anna",
    "play one of these songs",
    "what is on my screen",
    "summarise this page",
    "scroll",
    "faster",
    "what is 9/11?",
    "what's 24/7",
    "what is 50/50?",
    "what is 737-800",
    "what's 80/20",
    "pick one of these songs and play it",
    "choose from the menu and click save",
    "can you pick one of these two shirts and add it to the cart",
    "choose one of the top results or the last one",
  ]) {
    expect(ask(text), text).toBeNull();
  }
});

it("still works out what only looks like that", () => {
  expect(ask("9/11")?.value).toBe("0.8181818182");
  expect(ask("what is 9 / 12?")?.value).toBe("0.75");
  for (const [text, value] of [
    ["how much is 120/4?", "30"],
    ["what is 100-20", "80"],
    ["what's 1200/12", "100"],
    ["how much is 50/50", "1"],
  ]) {
    expect(ask(text as string)?.value, text).toBe(value);
  }
  expect(["pizza", "pasta"]).toContain(ask("choose between pizza and pasta")?.value);
  expect(["a", "b", "the c"]).toContain(ask("pick one of a, b or the c")?.value);
});

it("is quick, whatever is typed", () => {
  const start = performance.now();
  for (const text of [
    "(".repeat(400),
    "1 ".repeat(240),
    `${"9".repeat(200)} km in m`,
    "a".repeat(9_999),
  ]) {
    ask(text);
  }
  expect(performance.now() - start).toBeLessThan(200);
});

it("says what kind of answer it is", () => {
  const kinds: Record<string, AnswerKind> = {
    "2+2": "sum",
    "1 km in m": "unit",
    "1 euro in dollars": "money",
    today: "date",
    now: "time",
    "#fff": "colour",
    d20: "chance",
    "10 in binary": "code",
  };
  for (const [text, kind] of Object.entries(kinds)) expect(ask(text)?.kind, text).toBe(kind);
});
