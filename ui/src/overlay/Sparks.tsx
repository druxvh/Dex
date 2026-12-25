import { motion, useReducedMotion } from "motion/react";
import { HEART } from "./Eyes";
import type { Mood } from "./mood";

/** In a box of 20 by 18, like the heart. */
const STAR =
  "M10 0c.900 5.600 2.700 8 9 9-6.300 1-8.100 3.400-9 9-.900-5.600-2.700-8-9-9 6.300-1 8.100-3.400 9-9z";

/** Where each one goes from the lower edge of the notch, how large it is and when it sets off. */
const WAYS = [
  { x: -54, y: 20, size: 11, delay: 0.12 },
  { x: -26, y: 40, size: 15, delay: 0 },
  { x: -4, y: 28, size: 9, delay: 0.3 },
  { x: 24, y: 46, size: 13, delay: 0.16 },
  { x: 52, y: 24, size: 10, delay: 0.06 },
];

/** What a kind word sets free: hearts or little stars, and a ring when Dex hears its name. */
export function Sparks({ mood, scale }: { mood: Mood; scale: number }) {
  if (useReducedMotion()) return null;
  if (mood === "called") return <span className="notch-called" />;
  if (mood !== "loved" && mood !== "thanked") return null;
  return (
    <span key={mood} className="sparks" data-kind={mood} aria-hidden="true">
      {WAYS.map(({ x, y, size, delay }) => (
        <motion.svg
          key={x}
          viewBox="0 0 20 18"
          width={size * scale}
          height={size * scale * 0.9}
          initial={{ opacity: 0, x: x * 0.4 * scale, y: -6, scale: 0.3, rotate: 0 }}
          animate={{
            opacity: [0, 1, 1, 0],
            x: x * scale,
            y: y * scale,
            scale: [0.3, 1.1, 1, 0.7],
            rotate: x * 0.5,
          }}
          transition={{ duration: 1.5, delay: 0.15 + delay, ease: "easeOut" }}
        >
          <path d={mood === "loved" ? HEART : STAR} />
        </motion.svg>
      ))}
    </span>
  );
}
