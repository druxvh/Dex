import { afterEach, expect, it, vi } from "vitest";
import { type Answer, answer, here, type Rates } from "./answers";
import { goOn, lookUp } from "./lookup";

afterEach(() => void vi.useRealTimers());

const table = (inr: number): Rates =>
  new Map([
    ["USD", { rate: 1, day: "2026-12-28" }],
    ["INR", { rate: inr, day: "2026-12-28" }],
    ["EUR", { rate: 0.5, day: "2026-12-28" }],
  ]);

it("works out what somebody asks aloud, with the rates of today", async () => {
  const latest = { current: table(80) };
  const refresh = async () => {
    latest.current = table(90);
  };
  const found = await lookUp("Hey Dex, 100 dollars in rupees?", null, { latest, refresh });
  expect(found?.answer.copy).toBe("9000");
  expect(await lookUp("open Safari", null, { latest, refresh })).toBeNull();
});

it("takes the last rates if there are no others in time", async () => {
  vi.useFakeTimers();
  const latest = { current: table(80) };
  const found = lookUp("100 dollars in rupees", null, {
    latest,
    refresh: () => new Promise(() => {}),
  });
  await vi.advanceTimersByTimeAsync(1_000);
  expect((await found)?.answer.copy).toBe("8000");
});

it("goes on with the question before", async () => {
  const source = { latest: { current: table(80) }, refresh: async () => {} };
  const first = await lookUp("100 dollars in rupees", null, source);
  const then = await lookUp("And in euros?", first, source);
  expect(then).toMatchObject({ text: "100 US dollars in euros", answer: { copy: "50" } });
  expect(await lookUp("and in euros", null, source)).toBeNull();
  const sum = await lookUp("47 times 19", null, source);
  expect((await lookUp("plus 7", sum, source))?.answer.copy).toBe("900");
  expect((await lookUp("and then divided by 2.", sum, source))?.answer.copy).toBe("446.5");
});

it("does not take everything for more of the same", () => {
  const [money, sum] = ["5 dollars in euros", "2 + 2"].map((text) => answer(text, here())) as [
    Answer,
    Answer,
  ];
  for (const text of ["open Notes", "in", "thanks", "and open it in Safari"]) {
    expect(goOn(text, money), text).toBeNull();
    expect(goOn(text, sum), text).toBeNull();
  }
  expect(goOn("in euros", sum)).toBeNull();
  expect(goOn("plus 2", money)).toBeNull();
});
