import { expect, it } from "vitest";
import type { Sheet } from "../bindings/Sheet";
import { copyOf, grow, type Page, readingTime } from "./sheet";

const read = (...parts: Sheet[]) => parts.reduce<Page | null>(grow, null) as Page;
const begins: Sheet = { type: "begins", request: "summarise this", goes_on: false };
const adds = (line: string): Sheet => ({ type: "adds", line });

it("grows line by line", () => {
  const page = read(
    begins,
    { type: "reads", source: "cats.example", is_whole: true },
    adds("# All about cats"),
    adds("- **Night:** they are `awake`."),
    adds("2. They _sleep_ a lot"),
    adds("## More"),
    adds("That is all."),
    { type: "ends" },
  );
  expect(page).toMatchObject({ source: "cats.example", title: "All about cats", isDone: true });
  expect(page.blocks.map(({ type }) => type)).toEqual(["point", "point", "heading", "text"]);
  expect(page.blocks[0]?.runs).toEqual([
    { text: "Night:", isBold: true },
    { text: " they are awake.", isBold: false },
  ]);
  expect(copyOf(page)).toBe(
    "All about cats\n\n• Night: they are awake.\n• They sleep a lot\nMore\nThat is all.",
  );
  expect(readingTime(page)).toBeGreaterThan(14_000);
});

it("shows links and code from outside as nothing but text", () => {
  const page = read(
    begins,
    adds("- See [the **bank**](javascript:alert(1)) <img src=x onerror=1>"),
  );
  expect(copyOf(page)).not.toMatch(/javascript|\*\*/);
  expect(copyOf(page)).toContain("<img src=x onerror=1>");
});

it("starts over with each request, and is gone if there was nothing", () => {
  expect(read(begins, adds("- a"), begins).blocks).toEqual([]);
  expect(read(begins, { type: "ends" })).toBeNull();
  expect(read(adds("- a"))).toBeNull();
});
