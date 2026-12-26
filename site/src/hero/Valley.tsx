import { useReducedMotion } from "motion/react";
import { type RefObject, useEffect, useRef, useState } from "react";
import { useTheme } from "../theme";
import { type Moment, openPainter } from "./painter";

/** Nothing moves fast in there, so this is enough. */
const FRAME_MS = 1000 / 24;
/** Seconds until all of the picture is there, and until day has become night. */
const BIRTH = 1.5;
const TURN = 1.15;
/** The picture goes on for this much of the first screen, under what comes after the hero. */
const TALL = 1.22;

/** The picture behind the hero. `words` is what has to be easy to read in front of it. */
export function Valley({ words }: { words: RefObject<HTMLElement | null> }) {
  const frame = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const isStill = useReducedMotion() ?? false;
  const [isPlain, setPlain] = useState(false);
  const now = useTheme();
  const wanted = useRef(now);
  const wake = useRef(() => {});

  useEffect(() => {
    wanted.current = now;
    wake.current();
  }, [now]);

  useEffect(() => {
    const [box, element] = [frame.current, canvas.current];
    if (!box || !element) return;
    const painter = openPainter(element);
    if (!painter) {
      setPlain(true);
      return;
    }
    const moment: Moment = {
      seconds: 40,
      shown: isStill ? 1 : 0,
      dark: wanted.current.theme === "dark" ? 1 : 0,
      origin: { x: 0, y: 0 },
      hand: { x: 0, y: 0, light: 0 },
    };
    let request = 0;
    let last = 0;
    let isSeen = true;
    let isReady = false;

    const tick = (time: number) => {
      const goal = wanted.current.theme === "dark" ? 1 : 0;
      const isBusy = moment.shown < 1 || moment.dark !== goal;
      request = isSeen && (!isStill || isBusy) ? requestAnimationFrame(tick) : 0;
      if (!isBusy && time - last < FRAME_MS - 3) return;
      const step = Math.min(0.1, (time - last) / 1000);
      last = time;
      moment.seconds += step;
      moment.shown = Math.min(1, moment.shown + step / BIRTH);
      const turn = isStill ? 1 : step / TURN;
      moment.dark += Math.max(-turn, Math.min(turn, goal - moment.dark));
      const { from } = wanted.current;
      if (from) moment.origin = { x: from.x, y: from.y + window.scrollY };
      moment.hand.light *= 0.95;
      painter.draw(moment);
    };
    wake.current = () => {
      if (!isReady || request !== 0) return;
      last = performance.now();
      request = requestAnimationFrame(tick);
    };

    const fit = () => {
      const [width, height] = [box.clientWidth, box.clientHeight];
      const block = words.current;
      if (width === 0 || height === 0 || !block) return;
      const { offsetLeft: x, offsetTop: y, offsetWidth, offsetHeight } = block;
      painter.fit({
        width,
        height,
        first: height / TALL,
        words: { x, y, width: offsetWidth, height: offsetHeight },
      });
      if (isReady) painter.draw(moment);
    };
    const move = (event: PointerEvent) => {
      if (event.pointerType !== "mouse") return;
      moment.hand = { x: event.clientX, y: event.clientY + window.scrollY, light: 1 };
    };

    // The system can take the graphics chip away from a page at any time.
    const give = () => setPlain(true);
    element.addEventListener("webglcontextlost", give);
    const resized = new ResizeObserver(fit);
    resized.observe(box);
    if (words.current) resized.observe(words.current);
    const seen = new IntersectionObserver(([entry]) => {
      isSeen = entry?.isIntersecting ?? false;
      if (isSeen) wake.current();
    });
    seen.observe(box);
    if (!isStill) window.addEventListener("pointermove", move, { passive: true });

    const isDark = moment.dark === 1;
    const first = isDark ? (["landByNight"] as const) : (["landByDay", "clouds"] as const);
    const later = isDark ? (["landByDay", "clouds"] as const) : (["landByNight"] as const);
    painter
      .load([...first])
      .then(() => {
        isReady = true;
        wake.current();
        return painter.load([...later]);
      })
      .catch(() => setPlain(true));
    return () => {
      cancelAnimationFrame(request);
      wake.current = () => {};
      resized.disconnect();
      seen.disconnect();
      element.removeEventListener("webglcontextlost", give);
      window.removeEventListener("pointermove", move);
    };
  }, [isStill, words]);

  return (
    <div className="valley" data-plain={isPlain} ref={frame} aria-hidden="true">
      <canvas ref={canvas} />
    </div>
  );
}
