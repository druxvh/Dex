import { useReducedMotion } from "motion/react";
import { useLayoutEffect, useRef } from "react";
import type { Point } from "../../../ui/src/bindings/Point";
import { ease } from "../../../ui/src/overlay/Hands";
import type { Work } from "../../../ui/src/overlay/model";
import type { Size } from "../../../ui/src/overlay/Notch";

const KEYFRAMES = 24;
const percent = (fraction: number) => `${fraction * 100}%`;

/** The pointer of the little Mac, with the marks that the app draws around a real one. */
export function Pointer({ work, screen }: { work: Work | null; screen: Size }) {
  const arrow = useRef<HTMLDivElement>(null);
  const isStill = useReducedMotion() ?? false;
  const glide = work?.glide ?? null;

  useLayoutEffect(() => {
    if (!arrow.current || !glide) return;
    const place = ({ x, y }: Point) =>
      `translate3d(${(x * screen.width).toFixed(1)}px, ${(y * screen.height).toFixed(1)}px, 0)`;
    const { from, to, millis } = glide;
    arrow.current.style.transform = place(to);
    if (isStill) return;
    const between = (a: number, b: number, done: number) => a + (b - a) * ease(done);
    const path = Array.from({ length: KEYFRAMES + 1 }, (_, step) => {
      const done = step / KEYFRAMES;
      return {
        transform: place({ x: between(from.x, to.x, done), y: between(from.y, to.y, done) }),
      };
    });
    const travel = arrow.current.animate(path, { duration: millis });
    return () => travel.cancel();
  }, [glide, isStill, screen]);

  const presses = work?.presses ?? 0;
  return (
    <>
      {work?.field && (
        <div
          className="hand-field"
          data-shown={work.at === "field"}
          style={{
            left: percent(work.field.x),
            top: percent(work.field.y),
            width: percent(work.field.width),
            height: percent(work.field.height),
          }}
        />
      )}
      <div ref={arrow} className="arrow" data-shown={glide !== null}>
        <div className="hand" data-shown={work?.at === "pointer"}>
          <span className="hand-ring" key={`ring-${presses}`} data-pressed={presses > 0} />
          {presses > 0 && <span className="hand-ripple" key={`ripple-${presses}`} />}
          <span className="hand-name">Dex</span>
        </div>
        <Arrow />
      </div>
    </>
  );
}

/** An arrow whose tip is at the upper left corner. */
export const Arrow = () => (
  <svg viewBox="0 0 16 22" className="arrow-shape" aria-hidden="true">
    <path d="M1 1v16.2l3.9-3.6 2.6 6 2.9-1.300-2.600-5.900h5.300z" />
  </svg>
);
