import { expect, it, vi } from "vitest";
import { movePointer, Strokes, watchPointer } from "./pointer";

/** Moves over these spots, one every so many milliseconds. */
const stroke = (spots: number[], every: number) => {
  const strokes = new Strokes();
  return spots.map((x, index) => strokes.move(x, index * every)).filter((kind) => kind !== null);
};
/** To and fro between 0 and 40, in steps of 20. */
const strokesOf = (turns: number) =>
  Array.from({ length: turns * 2 }, (_, index) => [0, 20, 40, 20][index % 4] ?? 0);

it("tells a caress from a pointer that passes by or rests", () => {
  expect(stroke([0, 20, 40, 60, 80, 100, 120, 140], 60)).toEqual([]);
  expect(stroke([50, 52, 49, 51, 48, 52, 50, 53, 49, 51], 60)).toEqual([]);
  expect(stroke(strokesOf(5), 100)).toEqual(["caress"]);
  expect(stroke(strokesOf(5), 500)).toEqual([]);
});

it("counts again while it goes on, and notices when it is too much", () => {
  expect(stroke(strokesOf(20), 110).length).toBeGreaterThan(2);
  expect(stroke(strokesOf(20), 110)).not.toContain("rub");
  expect(stroke(strokesOf(20), 60)).toContain("rub");
});

it("loses interest in a pointer that lies still", () => {
  vi.useFakeTimers();
  const seen: unknown[] = [];
  const stop = watchPointer((at) => seen.push(at));
  movePointer({ x: 1, y: 2 });
  vi.advanceTimersByTime(2000);
  movePointer({ x: 3, y: 4 });
  vi.advanceTimersByTime(2000);
  expect(seen).toEqual([
    { x: 1, y: 2 },
    { x: 3, y: 4 },
  ]);
  vi.advanceTimersByTime(1000);
  expect(seen.at(-1)).toBeNull();
  stop();
  movePointer({ x: 5, y: 6 });
  expect(seen).toHaveLength(3);
  vi.useRealTimers();
});
