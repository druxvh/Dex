import { expect, it } from "vitest";
import { perimeter } from "./perimeter";

it("moves at a constant speed, stays on the edge and closes the loop", () => {
  const [width, height, radius] = [340, 70, 26];
  const spots = perimeter(width, height, radius, 400);
  const steps = spots.slice(1).map((spot, index) => {
    const from = spots[index] ?? spot;
    return Math.hypot(spot.x - from.x, spot.y - from.y);
  });
  // Chords around a corner are slightly shorter than the arc they cut.
  expect(Math.max(...steps) / Math.min(...steps)).toBeLessThan(1.01);
  expect(spots.at(-1)).toEqual(spots[0]);
  for (const { x, y } of spots) {
    expect(x).toBeGreaterThanOrEqual(-1e-9);
    expect(x).toBeLessThanOrEqual(width + 1e-9);
    expect(y).toBeGreaterThanOrEqual(-1e-9);
    expect(y).toBeLessThanOrEqual(height + 1e-9);
  }
});

it("copes with a radius larger than the box", () => {
  for (const { x, y } of perimeter(40, 20, 99, 50)) {
    expect(Number.isFinite(x) && Number.isFinite(y)).toBe(true);
  }
});
