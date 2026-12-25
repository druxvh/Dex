import { useAnimate, useReducedMotion } from "motion/react";
import { useEffect } from "react";
import type { EyeShape } from "../bindings/EyeShape";
import type { Point } from "../bindings/Point";
import type { Mood } from "./mood";

const between = (low: number, high: number) => low + Math.random() * (high - low);

/** How one eye is held: its size, how far it leans in degrees, and how far down it sits. */
type Eye = { scaleX: number; scaleY: number; rotate: number; y: number };
const eye = (scaleY: number, scaleX = 1, rotate = 0, y = 0): Eye => ({ scaleX, scaleY, rotate, y });

type Pose = {
  left: Eye;
  right: Eye;
  /** Strength of the glow behind the eyes. */
  glow: number;
  /** How far the eyes wander, in pixels, and how many seconds they rest. Null: they do not. */
  gaze: { x: number; y: number; rest: [number, number] } | null;
};
const pose = (left: Eye, glow: number, gaze: Pose["gaze"], right = left): Pose => ({
  left,
  right,
  glow,
  gaze,
});

const POSES: Record<Mood, Pose> = {
  idle: pose(eye(1), 0.35, { x: 5, y: 1.6, rest: [1.6, 4.5] }),
  listening: pose(eye(1.16, 1.06), 0.75, { x: 1.2, y: 0.8, rest: [1.2, 2.4] }),
  thinking: pose(eye(0.82), 0.7, { x: 6, y: 2.4, rest: [0.5, 1.1] }),
  speaking: pose(eye(1), 0.75, { x: 2.6, y: 1, rest: [1, 2.2] }),
  waking: pose(eye(1), 0.6, null),
  happy: pose(eye(1), 0.85, null),
  startled: pose(eye(1.32, 1.2), 1, null),
  called: pose(eye(1.3, 1.14), 1, null),
  thanked: pose(eye(1), 0.95, null),
  praised: pose(eye(1), 0.5, null),
  loved: pose(eye(1), 1, null),
  focused: pose(eye(0.5, 1.18), 0.8, { x: 1.4, y: 0.6, rest: [0.25, 0.5] }),
  pointing: pose(eye(1.06, 1.04), 0.65, { x: 4, y: 1.6, rest: [1.2, 2.6] }),
  // One eye wider than the other: a raised eyebrow.
  asking: pose(eye(1.2, 1.08, 0, -1), 0.8, { x: 2, y: 1, rest: [1.4, 2.6] }, eye(0.78, 1, 0, 1)),
  // Leaning towards each other, like worried eyebrows.
  worried: pose(eye(0.86, 1, 16, 1), 0.45, { x: 2, y: 0.8, rest: [1.4, 3] }, eye(0.86, 1, -16, 1)),
  drowsy: pose(eye(0.42, 1.08, 0, 3), 0.22, { x: 2, y: 0.4, rest: [3, 6] }),
  asleep: pose(eye(0.11, 1.3, 0, 5), 0.12, null),
};

/** Movements of the whole face. Each begins and ends at rest, so moods can cut in. */
const BODY: Partial<Record<Mood, [Record<string, number[]>, number, "once" | "loop"]>> = {
  listening: [{ scale: [1, 1.06, 1] }, 1.8, "loop"],
  thinking: [{ rotate: [0, 4, 0, -4, 0] }, 3.4, "loop"],
  asleep: [{ y: [0, 1.8, 0], scale: [1, 0.96, 1] }, 4.4, "loop"],
  drowsy: [{ rotate: [0, 0, 5, 0], y: [0, 0, 2, 0] }, 5, "loop"], // nods off, and catches itself
  waking: [{ y: [3, 2, -2.5, 0], rotate: [0, -4, 4, 0] }, 1, "once"],
  happy: [{ y: [0, -4, 0, -2.5, 0], rotate: [0, -4, 0, 4, 0] }, 0.9, "once"],
  startled: [{ y: [0, -5, 0] }, 0.34, "once"],
  called: [{ y: [0, 2, -5, 0], scale: [1, 0.92, 1.12, 1] }, 0.5, "once"], // crouches and jumps
  thanked: [{ y: [0, 5, 5, -2, 0], scale: [1, 0.94, 0.94, 1.03, 1] }, 1.2, "once"], // a bow
  praised: [{ rotate: [0, 0, -7, -7, 5, 5, 0] }, 2.1, "once"],
  loved: [{ scale: [1, 1.16, 1, 1.16, 1, 1.1, 1] }, 1.8, "once"], // a heartbeat
  worried: [{ x: [0, -3, 3, -2, 2, 0] }, 0.5, "once"],
  asking: [{ rotate: [0, 9, 7, 7, 0] }, 2.6, "once"],
};
const REST = { x: 0, y: 0, rotate: 0, scale: 1 };
const SETTLE = { type: "spring", stiffness: 300, damping: 20 } as const;

/** Moods in which the eyes are shut, or too excited to blink. */
const UNBLINKING: Mood[] = [
  "asleep",
  "waking",
  "happy",
  "startled",
  "called",
  "thanked",
  "praised",
  "loved",
];

/** What some moods have in place of the eyes. */
const FACE: Partial<Record<Mood, "smile" | "heart" | "shades">> = {
  happy: "smile",
  thanked: "smile",
  loved: "heart",
  praised: "shades",
};

/** In a box of 20 by 18. */
export const HEART =
  "M10 17.500C4 13 .8 9.800.8 5.800.8 3 3 1 5.500 1 7.400 1 9 2 10 3.700 11 2 12.600 1 14.500 1 17 1 19.200 3 19.200 5.800c0 4-3.200 7.200-9.200 11.700z";

type Props = {
  mood: Mood;
  shape: EyeShape;
  /** Size of the notch: 1 is medium. */
  scale: number;
  /** Direction of what Dex looks at, from -1 to 1, or null if it looks around. */
  toward: Point | null;
};

/** Two eyes that blink, look around, and show what is going on. */
export function Eyes({ mood, shape, scale, toward }: Props) {
  const still = useReducedMotion() ?? false;
  const [scope, animate] = useAnimate<HTMLDivElement>();
  const [towardX, towardY] = [toward?.x, toward?.y];

  // Blinking: at irregular intervals, sometimes twice, and now and then a wink.
  useEffect(() => {
    if (still || UNBLINKING.includes(mood)) return;
    const sleepy = mood === "drowsy";
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    const blink = async () => {
      const chance = Math.random();
      const wink = mood === "idle" && chance > 0.93;
      const times = !sleepy && chance < 0.22 ? 2 : 1;
      for (let time = 0; time < times && !stopped; time++) {
        await animate(
          wink ? ".eye-right .eye-lid" : ".eye-lid",
          { scaleY: [1, 0.06, 1] },
          {
            duration: sleepy ? 0.9 : wink ? 0.34 : between(0.15, 0.23),
            times: [0, 0.42, 1],
            ease: "easeInOut",
          },
        );
      }
      if (!stopped) timer = setTimeout(blink, between(1800, sleepy ? 3600 : 6200));
    };
    timer = setTimeout(blink, between(600, 2400));
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [animate, mood, still]);

  // Gaze: short jumps with rests in between, as real eyes do. They stay near a target.
  useEffect(() => {
    if (still) return;
    const { gaze } = POSES[mood];
    const spring = { type: "spring", stiffness: 260, damping: 24 } as const;
    const at = { x: (towardX ?? 0) * 7, y: (towardY ?? 0) * 3.5 };
    const go = (x: number, y: number) =>
      animate(".eye-gaze", { x: x * scale, y: y * scale }, spring);
    if (!gaze) {
      go(at.x, at.y);
      return;
    }
    let timer: ReturnType<typeof setTimeout>;
    const look = () => {
      if (towardX !== undefined) {
        go(at.x + between(-0.8, 0.8), at.y + between(-0.4, 0.4));
      } else if (Math.random() < 0.35) {
        go(0, 0);
      } else {
        const y = between(-gaze.y, gaze.y);
        go(between(-gaze.x, gaze.x), mood === "thinking" ? -Math.abs(y) : y); // up, to think
      }
      timer = setTimeout(look, between(...gaze.rest) * 1000);
    };
    look();
    return () => clearTimeout(timer);
  }, [animate, mood, still, scale, towardX, towardY]);

  // Posture of each eye. While speaking, both squash and stretch to an uneven beat.
  useEffect(() => {
    const { left, right, glow } = POSES[mood];
    const settle = still ? { duration: 0 } : SETTLE;
    const face = FACE[mood];
    const swap = { duration: still ? 0 : 0.14 };
    animate(".eye-lid", { opacity: face ? 0 : 1 }, swap);
    for (const part of ["smile", "heart"]) {
      const shown = face === part;
      animate(`.eye-${part}`, { opacity: shown ? 1 : 0, scale: shown ? 1 : 0.6 }, swap);
    }
    // The glasses drop in from above, and go up again.
    const worn = face === "shades";
    const drop = worn && !still ? ({ type: "spring", stiffness: 420, damping: 17 } as const) : swap;
    animate(".eye-shades", { y: worn ? 0 : -18 * scale }, drop);
    animate(".eye-shades", { opacity: worn ? 1 : 0 }, swap);
    animate(".eye-glow", { opacity: glow, scale: 1 }, { duration: still ? 0 : 0.4 });
    if (mood === "waking" && !still) {
      const opening = { scaleY: [0.08, 0.3, 0.1, 1.28, 1], scaleX: [1.3, 1.1, 1.25, 0.95, 1] };
      animate(".eye", { ...opening, rotate: 0, y: 0 }, { duration: 1, ease: "easeInOut" });
      return;
    }
    animate(".eye-left", { ...left, y: left.y * scale }, settle);
    animate(".eye-right", { ...right, y: right.y * scale }, settle);
    if (mood !== "speaking" || still) return;
    let timer: ReturnType<typeof setTimeout>;
    const beat = () => {
      const seconds = between(0.13, 0.24);
      const tall = between(0.62, 1.2);
      const ease = { duration: seconds, ease: "easeInOut" } as const;
      animate(".eye", { scaleY: tall, scaleX: 1 + (1 - tall) * 0.35 }, ease);
      animate(".eye-glow", { opacity: between(0.55, 1), scale: between(0.95, 1.25) }, ease);
      timer = setTimeout(beat, seconds * 1000);
    };
    beat();
    return () => clearTimeout(timer);
  }, [animate, mood, still, scale]);

  // The whole face: nods, bounces, tilts and breathes.
  useEffect(() => {
    if (still) return;
    const [moves, seconds, how] = BODY[mood] ?? [{}, 0, "once"];
    const resting = Object.entries(REST).filter(([name]) => !(name in moves));
    animate(".eye-body", Object.fromEntries(resting), SETTLE);
    if (seconds === 0) return;
    const repeat = how === "loop" ? Number.POSITIVE_INFINITY : 0;
    const playing = animate(".eye-body", moves, { duration: seconds, ease: "easeInOut", repeat });
    return () => playing.stop();
  }, [animate, mood, still]);

  return (
    <div
      ref={scope}
      className="flex h-7 items-center justify-center"
      data-mood={mood}
      aria-hidden="true"
    >
      <div className="eye-body">
        <div className="eye-gaze relative flex gap-3.5">
          {["left", "right"].map((side) => (
            <span key={side} className={`eye eye-${side}`} data-shape={shape}>
              <span className="eye-glow" />
              <span className="eye-lid" />
              <span className="eye-smile" />
              <svg viewBox="0 0 20 18" className="eye-heart" aria-hidden="true">
                <path d={HEART} />
              </svg>
            </span>
          ))}
          <svg viewBox="0 0 52 18" className="eye-shades" aria-hidden="true">
            <path d="M1 1h50v3.5h-1.6C49 12.5 45.6 17 39 17c-6.400 0-10-4-10.700-10.500h-4.600C23 13 19.400 17 13 17 6.400 17 3 12.500 2.600 4.500H1z" />
            <path d="M8 13 14.500 5M34 13 40.500 5" className="eye-glint" />
          </svg>
        </div>
      </div>
    </div>
  );
}
