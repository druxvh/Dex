import { useReducedMotion } from "motion/react";
import type { CSSProperties, ReactNode } from "react";
import { HEART } from "./glyphs";
import type { Mood } from "./mood";

/** One little thing: where it goes from the lower edge of the notch, and when it sets off. */
type Spark = {
  drawing: "heart" | "twinkle" | "note" | "notes" | "zed" | "paper" | "dot" | "dash";
  x: number;
  y: number;
  size: number;
  delay: number;
  /** How far it turns on its way, in degrees. */
  turn: number;
  color: string;
  /** How long it takes, if not as long as the others. */
  seconds?: number;
};

const ROSE = "#ff6f91";
const GOLD = "#ffd45e";
const spark = (
  drawing: Spark["drawing"],
  color: string,
  [x, y, size, delay, turn = x * 0.4]: [number, number, number, number, number?],
): Spark => ({ drawing, color, x, y, size, delay, turn });

const PAPER = ["var(--accent)", GOLD, ROSE, "var(--accent-trail)", "#fff"];

/** What each mood sets free. */
const SPARKS: Partial<Record<Mood, Spark[]>> = {
  loved: [
    spark("heart", ROSE, [-58, 26, 11, 0.1]),
    spark("heart", "#ff9fb6", [-30, 46, 16, 0.35]),
    spark("heart", ROSE, [-6, 34, 10, 0.9]),
    spark("heart", ROSE, [26, 52, 14, 0]),
    spark("heart", "#ff9fb6", [56, 30, 11, 0.6]),
  ],
  petted: [
    spark("heart", ROSE, [-44, 24, 9, 0]),
    spark("heart", "#ff9fb6", [10, 34, 11, 0.35]),
    spark("heart", ROSE, [46, 22, 8, 0.7]),
  ],
  thanked: [
    spark("twinkle", "var(--accent)", [-54, 22, 12, 0.35, 90]),
    spark("twinkle", "#fff", [-24, 40, 9, 0.7, 90]),
    spark("twinkle", "var(--accent)", [22, 46, 14, 0.5, 90]),
    spark("twinkle", "#fff", [54, 24, 10, 0.9, 90]),
  ],
  danced: [
    spark("note", "var(--accent)", [-60, 26, 14, 0.1]),
    spark("notes", "var(--accent-trail)", [44, 40, 16, 0.7]),
    spark("notes", "var(--accent)", [-34, 46, 15, 1.4]),
    spark("note", "var(--accent-trail)", [62, 24, 13, 2.1]),
  ],
  // They only drift away for a while. After that, nothing moves any more but the breath.
  asleep: [
    spark("zed", "rgb(255 255 255 / 0.9)", [16, 16, 9, 0.4, 8]),
    spark("zed", "rgb(255 255 255 / 0.9)", [28, 28, 12, 1.6, 12]),
    spark("zed", "rgb(255 255 255 / 0.9)", [20, 22, 10, 2.9, 8]),
  ],
  dismissed: [
    spark("zed", "rgb(255 255 255 / 0.9)", [24, 18, 10, 1.3, 8]),
    spark("zed", "rgb(255 255 255 / 0.9)", [38, 32, 14, 1.9, 12]),
  ],
  dizzy: [
    spark("twinkle", GOLD, [-46, 20, 10, 0, 180]),
    spark("twinkle", GOLD, [0, 32, 9, 0.5, 180]),
    spark("twinkle", GOLD, [46, 20, 10, 1, 180]),
  ],
  spooked: [-40, -16, 16, 40].map((x) => spark("dash", "#fff", [x, 15, 10, 0, x * -0.9])),
  cheered: Array.from({ length: 26 }, (_, index) => {
    const x = ((index * 67) % 220) - 110;
    const y = 38 + ((index * 43) % 86);
    const color = PAPER[index % PAPER.length] ?? GOLD;
    const drawing = index % 4 === 0 ? "dot" : "paper";
    const paper = spark(drawing, color, [x, y, 7 + (index % 5), (index % 9) * 0.04, x * 3 + 220]);
    return { ...paper, seconds: 1.5 + ((index * 5) % 11) / 10 };
  }),
};

/** In a box of 20 by 20, around the middle. */
const DRAWINGS: Record<Spark["drawing"], ReactNode> = {
  heart: <path d={HEART} transform="scale(1.350)" />,
  twinkle: (
    <path d="M0-9.500C1.100-3 3-1.100 9.500 0 3 1.100 1.100 3 0 9.500-1.100 3-3 1.100-9.500 0-3-1.100-1.100-3 0-9.500z" />
  ),
  note: (
    <path d="M-1.500-8.500C2.500-8 6-5.500 5.500-.5 4-3 2-4 .7-4.200V4.700a3.900 3.300 0 1 1-2.200-2.900z" />
  ),
  notes: (
    <path d="M-5-7.500 8-9.500V4.200a3.300 2.900 0 1 1-2.100-2.700v-6.700l-8.800 1.400V6.400a3.300 2.900 0 1 1-2.100-2.700z" />
  ),
  zed: (
    <path
      d="M-5.500-7H5.500L-5.500 7H5.500"
      fill="none"
      stroke="currentColor"
      strokeWidth="3.600"
      strokeLinecap="round"
      strokeLinejoin="round"
    />
  ),
  paper: <rect x="-8" y="-4.500" width="16" height="9" rx="1.500" />,
  dot: <circle r="5" />,
  dash: <rect x="-1.800" y="-8" width="3.600" height="16" rx="1.800" />,
};

/** What a kind word sets free below the notch, and a ring when Dex hears its name. */
export function Sparks({ mood }: { mood: Mood }) {
  if (useReducedMotion()) return null;
  if (mood === "called") return <span className="notch-called" />;
  const sparks = SPARKS[mood];
  if (!sparks) return null;
  return (
    <span key={mood} className="sparks" data-mood={mood} aria-hidden="true">
      {sparks.map(({ drawing, x, y, size, delay, turn, color, seconds }) => (
        <span
          key={`${x} ${delay}`}
          className="spark"
          style={
            {
              "--x": x,
              "--delay": `${delay}s`,
              ...(seconds && { "--seconds": `${seconds}s` }),
            } as CSSProperties
          }
        >
          <svg
            viewBox="-10 -10 20 20"
            style={{ "--s": size, "--y": y, "--turn": `${turn}deg`, color } as CSSProperties}
            aria-hidden="true"
          >
            {DRAWINGS[drawing]}
          </svg>
        </span>
      ))}
    </span>
  );
}
