/**
 * The picture beside the sign-in: Dex in front of its own light, above hills at night.
 *
 * It is worked out here and not loaded, so it is sharp on every screen and adds nothing to the
 * size of the app. Everything that moves in it comes back to where it began, so it can be repeated.
 */

/** Size of the picture in dots, and of a dot on the screen. settings.css has the same. */
export const WIDTH = 216;
export const HEIGHT = 288;

type Colour = readonly [number, number, number];
const BLACK: Colour = [5, 7, 9];
/** From dark to light. Both begin with the same, so that shadows have no colour. */
export const MINT: readonly Colour[] = [
  BLACK,
  [11, 29, 32],
  [24, 70, 71],
  [70, 158, 149],
  [166, 247, 234],
];
export const BLUE: readonly Colour[] = [
  BLACK,
  [15, 18, 38],
  [36, 42, 86],
  [88, 100, 178],
  [169, 182, 255],
];
export const LEVELS = MINT.length;

const TURN = Math.PI * 2;
/** Where Dex is, half its width and height, and how round it is. All in heights of the picture. */
const DEX = { x: 0.375, y: 0.33, width: 0.135, height: 0.07, corner: 0.036 };
const EYES = { apart: 0.036, width: 0.0125, height: 0.032 };
/** From front to back: where a hill is, how high and wide it rolls, and how green it is. */
const HILLS = [
  { at: 0.9, height: 0.05, waves: 0.9, shift: 0.62, green: 0.95 },
  { at: 0.77, height: 0.045, waves: 1.25, shift: 0.12, green: 0.7 },
  { at: 0.66, height: 0.035, waves: 1.6, shift: 0.55, green: 0.35 },
  { at: 0.575, height: 0.022, waves: 2.3, shift: 0.2, green: 0.1 },
];

/**
 * What a place looks like. Its brightness is `base` and up to `swing` more, whenever a wave comes by.
 * `phase` is when that is. `green` goes from 0, which is blue, to 1.
 */
export type Light = { base: number; swing: number; phase: number; green: number };

const clamp = (value: number) => Math.min(1, Math.max(0, value));

/** How bright a place is. `time` goes from 0 to 1, and then everything is as it was at 0. */
export const brightness = ({ base, swing, phase }: Light, time: number) =>
  clamp(base + swing * (0.5 + 0.5 * Math.cos(TURN * (phase - time))) ** 3);

/** How far a place is outside of a rounded box around the origin. */
function outside(x: number, y: number, width: number, height: number, corner: number): number {
  const across = Math.abs(x) - width + corner;
  const down = Math.abs(y) - height + corner;
  const beyond = Math.hypot(Math.max(across, 0), Math.max(down, 0));
  return beyond + Math.min(Math.max(across, down), 0) - corner;
}

/** How far the eyes are open. They blink once, late in the round. */
const openness = (time: number) => clamp(Math.abs(time - 0.8) / 0.02 - 0.1);

/** Whether a place is in one of the eyes. */
export function isEye(x: number, y: number, time: number): boolean {
  const height = Math.max(0.003, EYES.height * openness(time));
  const besides = Math.abs(x - DEX.x) - EYES.apart;
  return outside(besides, y - DEX.y, EYES.width, height, Math.min(0.009, height)) < 0;
}

/** The light at a place, with `y` from 0 to 1 and `x` in the same unit. */
export function light(x: number, y: number): Light {
  const besides = x - DEX.x;
  const lit = 0.45 + 0.55 * Math.exp(-((besides / 0.3) ** 2));
  for (const [index, hill] of HILLS.entries()) {
    const ridge =
      hill.at +
      hill.height * Math.sin(TURN * (x * hill.waves + hill.shift)) +
      hill.height * 0.35 * Math.sin(TURN * (x * hill.waves * 2.7 + hill.shift * 3));
    const depth = y - ridge;
    if (depth < 0) continue;
    const edge = 0.5 * Math.exp(-depth / 0.012);
    const slope = 0.24 * Math.exp(-depth / 0.09);
    return {
      base: (edge + slope) * lit,
      swing: 0.3 * Math.exp(-depth / 0.2) * lit,
      phase: depth * 13 + 0.5 * Math.sin(TURN * (x * 1.4 + index * 0.3)),
      green: hill.green,
    };
  }
  const away = outside(besides, y - DEX.y, DEX.width, DEX.height, DEX.corner);
  if (away < 0) return { base: 0, swing: 0, phase: 0, green: 1 };
  const edge = 0.3 * Math.exp(-away / 0.01);
  const glow = 0.4 * Math.exp(-away / 0.1);
  const haze = 0.12 * clamp((y - 0.3) / 0.3);
  return {
    base: 0.04 + edge + glow + haze,
    swing: 0.2 * Math.exp(-away / 0.26),
    phase: away * 10,
    green: clamp(1.1 - away / 0.15),
  };
}

/** A grid of thresholds in which each step is far from the last one, so no pattern stands out. */
const GRID = [0, 1, 2].reduce<number[][]>(
  (grid) => {
    const size = grid.length;
    const at = (x: number, y: number) => (grid[y % size]?.[x % size] ?? 0) * 4;
    const order = [
      [0, 2],
      [3, 1],
    ];
    return Array.from({ length: size * 2 }, (_, y) =>
      Array.from(
        { length: size * 2 },
        (_, x) => at(x, y) + (order[y < size ? 0 : 1]?.[x < size ? 0 : 1] ?? 0),
      ),
    );
  },
  [[0]],
);

/** Above 0 and below 1. */
export function threshold(x: number, y: number): number {
  return ((GRID[y & 7]?.[x & 7] ?? 0) + 0.5) / 64;
}

/** Which of the colours a dot gets. A brightness between two of them becomes a mix of dots. */
export const level = (bright: number, x: number, y: number) =>
  Math.min(LEVELS - 1, Math.floor(bright * (LEVELS - 1) + threshold(x, y)));

/** A pointer that stands on a hill, as small as somebody far away. */
const POINTER = [
  "#",
  "##",
  "#o#",
  "#oo#",
  "#ooo#",
  "#oooo#",
  "#ooooo#",
  "#oooooo#",
  "#ooooooo#",
  "#oooo####",
  "#oo#oo#",
  "#o# #oo#",
  "##  #oo#",
  "#    ##",
];
const POINTER_AT = { x: 156, y: 194 };

/** Returns what draws the picture at a moment. Only the waves and the eyes have to be new then. */
export function painter(): (time: number) => ImageData {
  const places = Array.from({ length: WIDTH * HEIGHT }, (_, index) => {
    const [x, y] = [index % WIDTH, Math.floor(index / WIDTH)];
    const here = light(x / HEIGHT, y / HEIGHT);
    const pointer = POINTER[y - POINTER_AT.y]?.[x - POINTER_AT.x] ?? " ";
    const isMint = pointer !== " " || here.green > threshold(x + 3, y + 5);
    const colours = isMint ? MINT : BLUE;
    return { x, y, here, colours, pointer, isDark: here.base === 0 };
  });
  return (time) => {
    const image = new ImageData(WIDTH, HEIGHT);
    let at = 0;
    for (const { x, y, here, colours, pointer, isDark } of places) {
      let shade = level(brightness(here, time), x, y);
      if (pointer !== " ") shade = pointer === "o" ? LEVELS - 1 : 0;
      else if (isDark && isEye(x / HEIGHT, y / HEIGHT, time)) shade = LEVELS - 1;
      const [red, green, blue] = colours[shade] ?? BLACK;
      image.data[at++] = red;
      image.data[at++] = green;
      image.data[at++] = blue;
      image.data[at++] = 255;
    }
    return image;
  };
}

/** Each value becomes the mean of those around it, `step` apart. Three times is close to a lens. */
function soften(values: Float32Array, step: number, length: number, reach: number) {
  const at = (index: number, offset: number) => {
    const line = Math.floor(index / step) % length;
    const moved = Math.min(length - 1, Math.max(0, line + offset));
    return values[index + (moved - line) * step] ?? 0;
  };
  return values.map((_, index) => {
    let sum = 0;
    for (let offset = -reach; offset <= reach; offset++) sum += at(index, offset);
    return sum / (2 * reach + 1);
  });
}

/** The same place out of focus, for behind the window's content. */
export function blur(width: number, height: number): ImageData {
  const image = new ImageData(width, height);
  /** Somewhere between two of the colours. */
  const mix = (colours: readonly Colour[], bright: number, channel: number) => {
    const at = bright * (LEVELS - 1);
    const [low, high] = [colours[Math.floor(at)] ?? BLACK, colours[Math.ceil(at)] ?? BLACK];
    return (low[channel] ?? 0) * (1 - (at % 1)) + (high[channel] ?? 0) * (at % 1);
  };
  for (const channel of [0, 1, 2]) {
    let values = Float32Array.from({ length: width * height }, (_, index) => {
      // Dex is to the left, behind the picture, so that its light reaches past the card.
      const x = ((index % width) / width) * 1.1 - 0.055;
      const here = light(x, 0.16 + 0.74 * (Math.floor(index / width) / height));
      const bright = brightness(here, 0.2);
      return (
        mix(MINT, bright, channel) * here.green + mix(BLUE, bright, channel) * (1 - here.green)
      );
    });
    for (const _ of [1, 2, 3]) values = soften(soften(values, 1, width, 3), width, height, 3);
    for (const [index, value] of values.entries()) image.data[index * 4 + channel] = value * 1.25;
  }
  for (let at = 3; at < image.data.length; at += 4) image.data[at] = 255;
  return image;
}
