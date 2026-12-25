/** The accents of the app, each from dark to light, for the dots of the pictures. */

import { BLUE, MINT } from "../../ui/src/settings/landscape";

export type Ramp = typeof MINT;

const VIOLET: Ramp = [
  [0, 0, 0],
  [34, 20, 58],
  [84, 50, 138],
  [156, 108, 226],
  [212, 190, 255],
];
const ROSE: Ramp = [
  [0, 0, 0],
  [56, 16, 32],
  [138, 40, 78],
  [232, 96, 132],
  [255, 192, 206],
];
const AMBER: Ramp = [
  [0, 0, 0],
  [54, 28, 10],
  [140, 76, 24],
  [240, 160, 72],
  [255, 224, 160],
];

/** From blue, `green` 0, to mint, `green` 1. */
export const NIGHT = [BLUE, MINT];
/** One mixture for each photo, and all of them for the name at the end. */
export const MIXTURES = {
  general: [MINT, BLUE, VIOLET],
  model: [BLUE, VIOLET, ROSE],
  voice: [AMBER, ROSE, VIOLET],
  appearance: [MINT, BLUE, ROSE, AMBER],
  all: [MINT, BLUE, VIOLET, ROSE, AMBER],
};
