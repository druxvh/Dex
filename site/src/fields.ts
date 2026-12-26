/** What the moving pictures of the page look like. Dither.tsx draws them. */

import type { Light } from "../../ui/src/settings/landscape";

/** The light at a place. `x` is 0 in the middle, `y` goes from 0 to 1, both in heights.
 */
export type Field = (x: number, y: number) => Light;

const TURN = Math.PI * 2;
const NOTHING: Light = { base: 0, swing: 0, phase: 0, green: 1 };

/** Folds of light like silk, that go through all colours from one corner to the other. */
export const silk = (columns: number, rows: number): Field => {
  const wide = columns / rows;
  return (x, y) => {
    const across = x / wide + 0.5;
    const bend = 0.13 * Math.sin(TURN * (across * 0.8 + y * 0.5)) + 0.05 * Math.sin(TURN * y * 1.7);
    return {
      base: 0.4 + 0.14 * Math.sin(TURN * (across * 0.9 - y * 0.7)),
      swing: 0.42,
      phase: (across * 1.5 + y) * 1.2 + bend * 2,
      green: Math.min(1, Math.max(0, across * 0.72 + y * 0.28 + bend)),
    };
  };
};

/**
 * The name in large letters, with waves of light that rise through it. `ink` is 0 to 1,
 * and `wide` is the width of the picture in heights.
 */
export const letters =
  (ink: (x: number, y: number) => number, wide: number): Field =>
  (x, y) => {
    const covered = ink(x, y);
    if (covered < 0.5) return NOTHING;
    return {
      base: 0.18 + 0.4 * y,
      swing: 0.36,
      phase: -y * 2.2 + 0.25 * Math.sin(TURN * x * 0.7),
      green: Math.min(1, Math.max(0, x / wide + 0.5)),
    };
  };
