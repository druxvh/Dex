/** What the moving pictures of the page look like. Dither.tsx draws them. */

import type { Light } from "../../ui/src/settings/landscape";

/** The light at a place. `x` is 0 in the middle, `y` goes from 0 to 1, both in heights.
 */
export type Field = (x: number, y: number) => Light;

const TURN = Math.PI * 2;
const NOTHING: Light = { base: 0, swing: 0, phase: 0, green: 1 };

/** From front to back. */
const HILLS = [
  { at: 0.93, height: 0.045, waves: 0.42, shift: 0.62, green: 0.95 },
  { at: 0.84, height: 0.04, waves: 0.58, shift: 0.1, green: 0.7 },
  { at: 0.765, height: 0.032, waves: 0.8, shift: 0.52, green: 0.35 },
  { at: 0.705, height: 0.02, waves: 1.15, shift: 0.2, green: 0.08 },
];

/** Hills at night, in the light of the notch at the upper edge of the window. */
export const hills: Field = (x, y) => {
  const lit = 0.28 + 0.72 * Math.exp(-((x / 0.62) ** 2));
  for (const [index, hill] of HILLS.entries()) {
    const ridge =
      hill.at +
      hill.height * Math.sin(TURN * (x * hill.waves + hill.shift)) +
      hill.height * 0.35 * Math.sin(TURN * (x * hill.waves * 2.7 + hill.shift * 3));
    const depth = y - ridge;
    if (depth < 0) continue;
    return {
      base: (0.5 * Math.exp(-depth / 0.006) + 0.2 * Math.exp(-depth / 0.05)) * lit,
      swing: 0.3 * Math.exp(-depth / 0.12) * lit,
      phase: depth * 17 + 0.5 * Math.sin(TURN * (x * 0.9 + index * 0.3)),
      green: hill.green,
    };
  }
  // Rings around the notch. They keep away from the words in the middle.
  const away = Math.hypot(x, y);
  const near = 0.3 * Math.exp(-away / 0.07);
  const low = Math.max(0, (y - 0.5) / 0.2);
  return {
    base: near + 0.05 * Math.min(1, low),
    swing: 0.17 * Math.exp(-away / 0.16) + 0.07 * Math.min(1, low),
    phase: away * 9,
    green: Math.max(0, 1 - away / 0.22),
  };
};

/** Light around the large notch in the middle. */
export const halo: Field = (x, y) => {
  const across = Math.max(0, Math.abs(x) - 0.09);
  const down = Math.max(0, Math.abs(y - 0.5) - 0.055);
  const away = Math.hypot(across, down);
  const fade = Math.min(1, (0.5 - Math.abs(y - 0.5)) / 0.16);
  return {
    base: 0.5 * Math.exp(-away / 0.075) * fade,
    swing: 0.3 * Math.exp(-away / 0.24) * fade,
    phase: away * 8,
    green: Math.max(0, 1.1 - away / 0.24),
  };
};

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
