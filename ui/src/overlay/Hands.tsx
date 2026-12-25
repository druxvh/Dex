import { useReducedMotion } from "motion/react";
import { useLayoutEffect, useRef } from "react";
import type { Point } from "../bindings/Point";
import type { Work } from "./model";

const KEYFRAMES = 24;
const percent = (fraction: number) => `${fraction * 100}%`;

/** The path of least jerk. The pointer moves by it too: see dex-actuation/src/glide.rs. */
export const ease = (time: number) => time ** 3 * (10 - 15 * time + 6 * time ** 2);

const place = ({ x, y }: Point) =>
  `translate3d(${(x * window.innerWidth).toFixed(1)}px, ${(y * window.innerHeight).toFixed(1)}px, 0)`;

/**
 * Marks what Dex's hands do: a ring that travels with the real pointer, a ripple for a click
 * and an outline around the field it types into.
 */
export function Hands({ work }: { work: Work | null }) {
  const ring = useRef<HTMLDivElement>(null);
  const still = useReducedMotion() ?? false;
  const glide = work?.glide ?? null;

  useLayoutEffect(() => {
    if (!ring.current || !glide) return;
    const { from, to, millis } = glide;
    ring.current.style.transform = place(to);
    if (still || millis === 0) return;
    const path = Array.from({ length: KEYFRAMES + 1 }, (_, step) => {
      const done = ease(step / KEYFRAMES);
      const between = (a: number, b: number) => a + (b - a) * done;
      return { transform: place({ x: between(from.x, to.x), y: between(from.y, to.y) }) };
    });
    const travel = ring.current.animate(path, { duration: millis });
    return () => travel.cancel();
  }, [glide, still]);

  return (
    <>
      <div ref={ring} className="hand" data-shown={work?.at === "pointer"} aria-hidden="true">
        <span className="hand-ring" key={`ring-${work?.presses}`} data-pressed={!!work?.presses} />
        {!!work?.presses && <span className="hand-ripple" key={`ripple-${work.presses}`} />}
        <span className="hand-name">Dex</span>
      </div>
      {work?.field && (
        <div
          className="hand-field"
          data-shown={work.at === "field"}
          aria-hidden="true"
          style={{
            left: percent(work.field.x),
            top: percent(work.field.y),
            width: percent(work.field.width),
            height: percent(work.field.height),
          }}
        />
      )}
    </>
  );
}
