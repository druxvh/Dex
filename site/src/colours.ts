/** The accents of the app for the dots of the pictures, from what is behind them to their brightest. */

import { BLUE, MINT } from "../../ui/src/settings/landscape";

export type Ramp = readonly (readonly [number, number, number])[];

const NIGHT = {
  mint: MINT,
  blue: BLUE,
  violet: [
    [0, 0, 0],
    [34, 20, 58],
    [84, 50, 138],
    [156, 108, 226],
    [212, 190, 255],
  ],
  rose: [
    [0, 0, 0],
    [56, 16, 32],
    [138, 40, 78],
    [232, 96, 132],
    [255, 192, 206],
  ],
  amber: [
    [0, 0, 0],
    [54, 28, 10],
    [140, 76, 24],
    [240, 160, 72],
    [255, 224, 160],
  ],
} satisfies Record<string, Ramp>;

/** On white, more light is more colour. */
const DAY = {
  mint: [
    [255, 255, 255],
    [219, 250, 244],
    [172, 240, 226],
    [116, 222, 206],
    [58, 188, 174],
  ],
  blue: [
    [255, 255, 255],
    [225, 238, 255],
    [180, 211, 255],
    [124, 176, 253],
    [74, 130, 240],
  ],
  violet: [
    [255, 255, 255],
    [239, 231, 255],
    [214, 196, 255],
    [180, 149, 250],
    [138, 100, 232],
  ],
  rose: [
    [255, 255, 255],
    [255, 230, 235],
    [255, 196, 208],
    [254, 148, 172],
    [236, 92, 128],
  ],
  amber: [
    [255, 255, 255],
    [255, 243, 219],
    [255, 224, 167],
    [253, 194, 108],
    [240, 152, 54],
  ],
} satisfies Record<string, Ramp>;

/** One mixture for each photo, and all colours for the name at the end. */
const mix = ({ mint, blue, violet, rose, amber }: Record<keyof typeof DAY, Ramp>) => ({
  general: [mint, blue, violet],
  model: [blue, violet, rose],
  voice: [amber, rose, violet],
  appearance: [mint, blue, rose, amber],
  try: [blue, violet, rose, amber],
  all: [mint, blue, violet, rose, amber],
});

export const MIXTURES = { light: mix(DAY), dark: mix(NIGHT) };
