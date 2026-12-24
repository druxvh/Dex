import { useAnimate, useReducedMotion } from "motion/react";
import { useEffect } from "react";
import type { AgentState } from "../bindings/AgentState";

const between = (low: number, high: number) => low + Math.random() * (high - low);

/** Where the eyes wander in each state, in pixels, and how long they rest there. */
const GAZE: Record<AgentState, { x: number; y: number; rest: [number, number] }> = {
  idle: { x: 5, y: 1.6, rest: [1.6, 4.5] },
  listening: { x: 1.2, y: 0.8, rest: [1.2, 2.4] },
  thinking: { x: 6, y: 2.4, rest: [0.5, 1.1] },
  speaking: { x: 2.6, y: 1, rest: [1, 2.2] },
};

/** Two eyes that blink, look around, and bounce while Dex speaks. */
export function Eyes({ state }: { state: AgentState }) {
  const still = useReducedMotion() ?? false;
  const [scope, animate] = useAnimate<HTMLDivElement>();

  // Blinking: at irregular intervals, sometimes twice.
  useEffect(() => {
    if (still) return;
    let timer: ReturnType<typeof setTimeout>;
    const blink = async () => {
      const times = Math.random() < 0.22 ? 2 : 1;
      for (let time = 0; time < times; time++) {
        await animate(
          ".eye-lid",
          { scaleY: [1, 0.06, 1] },
          { duration: between(0.15, 0.23), times: [0, 0.42, 1], ease: "easeInOut" },
        );
      }
      timer = setTimeout(blink, between(1800, 6200));
    };
    timer = setTimeout(blink, between(600, 2400));
    return () => clearTimeout(timer);
  }, [animate, still]);

  // Gaze: short jumps with rests in between, as real eyes do.
  useEffect(() => {
    if (still) return;
    let timer: ReturnType<typeof setTimeout>;
    const { x, y, rest } = GAZE[state];
    const look = () => {
      const home = Math.random() < 0.35;
      const target = home ? { x: 0, y: 0 } : { x: between(-x, x), y: between(-y, y) };
      if (state === "thinking") target.y = -Math.abs(target.y); // people look up to think
      animate(".eye-gaze", target, { type: "spring", stiffness: 260, damping: 24 });
      timer = setTimeout(look, between(...rest) * 1000);
    };
    look();
    return () => clearTimeout(timer);
  }, [animate, state, still]);

  // Posture: wide open when listening, squashing to an uneven beat when speaking.
  useEffect(() => {
    if (state !== "speaking" || still) {
      const open = state === "listening" ? 1.14 : state === "thinking" ? 0.82 : 1;
      animate(".eye", { scaleY: open, scaleX: 1 }, { type: "spring", stiffness: 300, damping: 20 });
      const glow = state === "idle" ? 0.35 : 0.75;
      animate(".eye-glow", { opacity: glow, scale: 1 }, { duration: 0.4 });
      return;
    }
    let timer: ReturnType<typeof setTimeout>;
    const beat = () => {
      const seconds = between(0.13, 0.24);
      const tall = between(0.62, 1.2);
      const spring = { duration: seconds, ease: "easeInOut" as const };
      animate(".eye", { scaleY: tall, scaleX: 1 + (1 - tall) * 0.35 }, spring);
      animate(".eye-glow", { opacity: between(0.55, 1), scale: between(0.95, 1.25) }, spring);
      timer = setTimeout(beat, seconds * 1000);
    };
    beat();
    return () => clearTimeout(timer);
  }, [animate, state, still]);

  return (
    <div ref={scope} className="flex h-7 items-center justify-center" aria-hidden="true">
      <div className="eye-gaze flex gap-3.5">
        {["left", "right"].map((side) => (
          <span key={side} className="eye relative block h-5.5 w-2.5">
            <span className="eye-glow" />
            <span className="eye-lid" />
          </span>
        ))}
      </div>
    </div>
  );
}
