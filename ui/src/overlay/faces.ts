import type { EyeGlyph, MouthGlyph } from "./glyphs";
import type { Mood } from "./mood";

/** How one eye is held: its size, how far it leans in degrees, and how far down it sits. */
export type Eye = {
  glyph: EyeGlyph;
  scaleX: number;
  scaleY: number;
  rotate: number;
  y: number;
};

type Face = {
  left: Eye;
  right: Eye;
  mouth: MouthGlyph | null;
  /** How far down the mouth sits, below the middle of the eyes. */
  drop: number;
  /** How red the cheeks are, from 0 to 1. */
  blush: number;
  /** Strength of the light behind the eyes. */
  glow: number;
  /** How far the eyes wander, in points, and how many seconds they rest. Null: they do not. */
  gaze: { x: number; y: number; rest: [number, number] } | null;
  /** Wears glasses. */
  shades: boolean;
  /** A drop that runs down: of sweat, or a tear. */
  drip: "sweat" | "tear" | null;
};

const eye = (glyph: EyeGlyph, pose: Partial<Eye> = {}): Eye => ({
  glyph,
  scaleX: 1,
  scaleY: 1,
  rotate: 0,
  y: 0,
  ...pose,
});

/** Both eyes alike, unless `face` says otherwise. */
const face = (both: Eye, face: Partial<Face> = {}): Face => ({
  left: both,
  right: both,
  mouth: null,
  drop: 5.5,
  blush: 0,
  glow: 0.3,
  gaze: null,
  shades: false,
  drip: null,
  ...face,
});

/** What each mood looks like. How it moves is in `style.css`. */
export const FACES: Record<Mood, Face> = {
  idle: face(eye("open"), { gaze: { x: 3.2, y: 1, rest: [1.6, 4.5] } }),
  listening: face(eye("open", { scaleX: 1.08, scaleY: 1.1 }), {
    glow: 0.7,
    gaze: { x: 1.2, y: 0.8, rest: [1.2, 2.4] },
  }),
  thinking: face(eye("open", { scaleY: 0.86 }), {
    mouth: "hmm",
    drop: 6,
    glow: 0.6,
    gaze: { x: 3.4, y: 1.8, rest: [0.6, 1.3] },
  }),
  speaking: face(eye("open", { scaleY: 0.94, y: -1 }), {
    mouth: "talk",
    drop: 6,
    glow: 0.6,
    gaze: { x: 1.6, y: 0.6, rest: [1, 2.2] },
  }),
  focused: face(eye("open", { scaleX: 1.12, scaleY: 0.56, y: -0.5 }), {
    mouth: "tongue",
    drop: 6,
    glow: 0.7,
    gaze: { x: 1.4, y: 0.6, rest: [0.25, 0.5] },
  }),
  pointing: face(eye("open", { scaleY: 0.96, y: -1 }), {
    mouth: "smile",
    drop: 6,
    glow: 0.6,
    gaze: { x: 3, y: 1.2, rest: [1.2, 2.6] },
  }),
  // One eye wider than the other: a raised eyebrow.
  asking: face(eye("open", { scaleX: 1.12, scaleY: 1.08, y: -1 }), {
    right: eye("open", { scaleY: 0.74, y: 0.5 }),
    mouth: "hmm",
    drop: 6.5,
    glow: 0.7,
    gaze: { x: 1.6, y: 1, rest: [1.4, 2.6] },
  }),
  // Leaning towards each other, like worried eyebrows.
  worried: face(eye("open", { scaleY: 0.82, rotate: 14 }), {
    right: eye("open", { scaleY: 0.82, rotate: -14 }),
    mouth: "wavy",
    drop: 7,
    glow: 0.35,
    drip: "sweat",
    gaze: { x: 1.6, y: 0.6, rest: [1.4, 3] },
  }),
  drowsy: face(eye("open", { scaleX: 1.12, scaleY: 0.36, y: 2.5 }), {
    glow: 0.2,
    gaze: { x: 1.6, y: 0.4, rest: [3, 6] },
  }),
  asleep: face(eye("shut", { y: 2 }), { mouth: "round", drop: 6, blush: 0.35, glow: 0.12 }),

  waking: face(eye("open"), { mouth: "yawn", drop: 6.5, glow: 0.5 }),
  happy: face(eye("smile"), { mouth: "smile", blush: 0.75, glow: 0.6 }),
  startled: face(eye("wide"), { mouth: "round", drop: 7.5, glow: 0.7 }),
  called: face(eye("open", { scaleX: 1.14, scaleY: 1.06, y: -1.5 }), {
    mouth: "smile",
    drop: 6.5,
    blush: 0.5,
    glow: 0.8,
  }),
  curious: face(eye("open", { scaleX: 1.12, scaleY: 1.04, y: -0.5 }), {
    right: eye("open", { scaleX: 1.02, scaleY: 0.9, y: 0.5 }),
    mouth: "smile",
    blush: 0.3,
    glow: 0.5,
  }),
  winking: face(eye("open", { y: -0.5 }), {
    right: eye("smile", { scaleX: 0.92, y: 0.5 }),
    mouth: "smile",
    blush: 0.4,
    glow: 0.4,
  }),
  humming: face(eye("shut"), { mouth: "cat", blush: 0.5, glow: 0.3 }),

  thanked: face(eye("smile", { y: -0.5 }), { mouth: "smile", drop: 5, blush: 1, glow: 0.6 }),
  praised: face(eye("flat"), { mouth: "smirk", drop: 9, glow: 0.4, shades: true }),
  loved: face(eye("heart", { y: -1 }), { mouth: "smile", drop: 7.5, blush: 0.8, glow: 0.4 }),
  greeted: face(eye("open", { scaleX: 1.1, scaleY: 1.02, y: -2 }), {
    right: eye("smile", { y: -1 }),
    mouth: "grin",
    drop: 6.5,
    blush: 0.8,
    glow: 0.6,
  }),
  flattered: face(eye("puppy", { y: -0.5 }), { mouth: "cat", drop: 7.5, blush: 1, glow: 0.4 }),
  petted: face(eye("shut", { y: -0.5 }), { mouth: "cat", drop: 5, blush: 1, glow: 0.5 }),
  amused: face(eye("squint", { y: -2 }), { mouth: "grin", drop: 6, blush: 0.9, glow: 0.6 }),
  cheered: face(eye("star", { y: -2 }), { mouth: "grin", drop: 7, blush: 0.8, glow: 0.4 }),
  scolded: face(eye("puppy", { rotate: 0, y: 0.5 }), {
    mouth: "sad",
    drop: 8.5,
    blush: 0.35,
    glow: 0.2,
    drip: "tear",
  }),
  dismissed: face(eye("shut", { y: 1 }), { mouth: "yawn", drop: 6.5, blush: 0.6, glow: 0.2 }),
  spooked: face(eye("wide", { scaleX: 1.06, scaleY: 1.1 }), {
    mouth: "wavy",
    drop: 9,
    glow: 0.6,
    drip: "sweat",
  }),
  danced: face(eye("smile", { y: -1.5 }), { mouth: "grin", drop: 5.5, blush: 0.9, glow: 0.7 }),
  dizzy: face(eye("spiral"), { mouth: "wavy", drop: 7.5, glow: 0.4 }),
};

/** All moods, for whoever wants to see them side by side. */
export const MOODS = Object.keys(FACES) as Mood[];
