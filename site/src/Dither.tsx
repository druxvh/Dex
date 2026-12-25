import { useReducedMotion } from "motion/react";
import { useEffect, useRef } from "react";
import { brightness, level, threshold } from "../../ui/src/settings/landscape";
import { NIGHT, type Ramp } from "./colours";
import type { Field } from "./fields";

/** Size of a dot, how often the picture changes, and how long until it repeats. */
const DOT = 3;
const FRAME_MS = 1000 / 14;
const ROUND_MS = 9000;
/** How far the light under the visitor's pointer reaches, in dots. */
const REACH = 46;

type Props = {
  /** Given the size in dots, returns what to draw. */
  field: (columns: number, rows: number) => Field;
  className?: string;
  /** Whether the visitor's pointer throws light. */
  torch?: boolean;
  /** The colours that `green` goes through, from 0 to 1. */
  ramps?: readonly Ramp[];
  /** Whether the light moves. */
  moving?: boolean;
};

/** A picture made of dots in a few colours, whose light moves. It rests while nobody sees it. */
export function Dither(props: Props) {
  const { field, className = "", torch = false, ramps = NIGHT, moving = true } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const reduced = useReducedMotion() ?? false;
  const still = reduced || !moving;

  useEffect(() => {
    const element = canvas.current;
    const context = element?.getContext("2d");
    if (!element || !context) return;
    let draw = (_: number) => {};
    let hand = { x: -999, y: -999 };
    let glow = 0;

    const prepare = () => {
      const columns = Math.ceil(element.clientWidth / DOT);
      const rows = Math.ceil(element.clientHeight / DOT);
      if (columns === 0 || rows === 0) return;
      element.width = columns;
      element.height = rows;
      const at = field(columns, rows);
      const places = Array.from({ length: columns * rows }, (_, index) => {
        const [x, y] = [index % columns, Math.floor(index / columns)];
        const light = at((x - columns / 2) / rows, y / rows);
        // Between two colours, some dots have the one and some the other.
        const mixed = light.green * (ramps.length - 1) + threshold(x + 3, y + 5);
        const colours = ramps[Math.min(ramps.length - 1, Math.floor(mixed))] ?? [];
        return { x, y, light, colours };
      }).filter(({ light }) => light.base + light.swing > 0.004);
      const image = context.createImageData(columns, rows);
      draw = (time) => {
        for (const { x, y, light, colours } of places) {
          let bright = brightness(light, time);
          if (glow > 0.01) {
            const far = (x - hand.x) ** 2 + (y - hand.y) ** 2;
            if (far < REACH ** 2 * 4) bright += glow * bright * 2.2 * Math.exp(-far / REACH ** 2);
          }
          const shade = level(Math.min(1, bright), x, y);
          const at = (y * columns + x) * 4;
          // The darkest colour is the page itself.
          const [red, green, blue] = colours[shade] ?? [0, 0, 0];
          image.data[at] = red;
          image.data[at + 1] = green;
          image.data[at + 2] = blue;
          image.data[at + 3] = shade === 0 ? 0 : 255;
        }
        context.putImageData(image, 0, 0);
      };
      draw(0.2);
    };

    let request = 0;
    let last = 0;
    const tick = (now: number) => {
      request = requestAnimationFrame(tick);
      if (now - last < FRAME_MS) return;
      last = now;
      glow *= 0.96;
      draw((now % ROUND_MS) / ROUND_MS);
    };
    const move = (event: PointerEvent) => {
      const area = element.getBoundingClientRect();
      hand = { x: (event.clientX - area.left) / DOT, y: (event.clientY - area.top) / DOT };
      glow = 1;
    };

    const resized = new ResizeObserver(prepare);
    resized.observe(element);
    const seen = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(request);
      if (entry?.isIntersecting && !still) request = requestAnimationFrame(tick);
    });
    seen.observe(element);
    if (torch && !still) window.addEventListener("pointermove", move, { passive: true });
    return () => {
      cancelAnimationFrame(request);
      resized.disconnect();
      seen.disconnect();
      window.removeEventListener("pointermove", move);
    };
  }, [field, ramps, still, torch]);

  return (
    <div className={`dither ${className}`} aria-hidden="true">
      <canvas ref={canvas} />
    </div>
  );
}
