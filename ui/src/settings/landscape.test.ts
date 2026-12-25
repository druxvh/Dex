import { expect, it, vi } from "vitest";
import { brightness, HEIGHT, isEye, LEVELS, level, light, painter, WIDTH } from "./landscape";

const places = Array.from({ length: 400 }, (_, index) => ({
  x: ((index * 37) % WIDTH) / HEIGHT,
  y: ((index * 101) % HEIGHT) / HEIGHT,
}));

it("comes back to where it began, so that nobody sees it repeat", () => {
  for (const { x, y } of places) {
    const here = light(x, y);
    expect(brightness(here, 1)).toBeCloseTo(brightness(here, 0), 9);
    expect(isEye(x, y, 1)).toBe(isEye(x, y, 0));
  }
});

it("moves, but only a little", () => {
  const swings = places.map(({ x, y }) => {
    const here = light(x, y);
    return Math.abs(brightness(here, 0.5) - brightness(here, 0));
  });
  expect(Math.max(...swings)).toBeGreaterThan(0.1);
  expect(Math.max(...swings)).toBeLessThan(0.35);
});

it("mixes dots of two colours so that they are as bright as they should be", () => {
  for (const bright of [0, 0.1, 0.33, 0.5, 0.8, 1]) {
    let sum = 0;
    for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) sum += level(bright, x, y);
    expect(sum / 64 / (LEVELS - 1)).toBeCloseTo(bright, 1);
  }
});

it("blinks once in a round", () => {
  const eye = { x: 0.375 + 0.036, y: 0.33 + 0.02 };
  const shut = Array.from({ length: 48 }, (_, at) => !isEye(eye.x, eye.y, at / 48));
  const count = shut.filter(Boolean).length;
  expect(count).toBeGreaterThan(0);
  expect(count).toBeLessThan(4);
});

it("fills the whole picture", () => {
  vi.stubGlobal(
    "ImageData",
    class {
      data: Uint8ClampedArray;
      constructor(width: number, height: number) {
        this.data = new Uint8ClampedArray(width * height * 4);
      }
    },
  );
  const { data } = painter()(0);
  expect(data).toHaveLength(WIDTH * HEIGHT * 4);
  expect(data.every((value, index) => index % 4 !== 3 || value === 255)).toBe(true);
});
