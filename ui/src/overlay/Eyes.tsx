import { useReducedMotion } from "motion/react";
import { type CSSProperties, type RefObject, useEffect, useId, useRef, useState } from "react";
import type { EyeShape } from "../bindings/EyeShape";
import type { Point } from "../bindings/Point";
import { type Spot, watchPointer } from "../lib/pointer";
import { type Eye, FACES } from "./faces";
import { EyeDrawing, MouthDrawing, Shades } from "./glyphs";
import type { Mood } from "./mood";

const between = (low: number, high: number) => low + Math.random() * (high - low);

type Props = {
  mood: Mood;
  shape: EyeShape;
  /** Direction of what Dex looks at, from -1 to 1, or null if it looks around. */
  toward: Point | null;
  /** Follows the pointer with its eyes, unless there is something else to look at. */
  watches?: boolean;
};

/** Moods in which Dex has time to watch the pointer. */
const WATCHFUL: Mood[] = ["idle", "curious", "listening", "called", "drowsy"];
/** How far away the pointer is, in pixels, when the eyes are half turned towards it. */
const HALF_WAY = { x: 170, y: 210 };

/**
 * Dex's face. It blinks, looks around, and shows what is going on.
 *
 * Whatever moves is a transform or an opacity that the browser animates on its own, so that a face
 * that is on the screen all day costs next to nothing.
 */
export function Eyes({ mood, shape, toward, watches = false }: Props) {
  const still = useReducedMotion() ?? false;
  const root = useRef<HTMLDivElement>(null);
  const mouth = useRef<HTMLSpanElement>(null);
  const shown = useShown(root, mood, still);
  useBlinking(root, shown, still);
  useGaze(root, shown, toward, watches && toward === null && WATCHFUL.includes(shown), still);
  useTalking(mouth, shown, still);
  const id = useId();
  const face = FACES[shown];
  return (
    <div ref={root} className="eyes" data-mood={shown} aria-hidden="true">
      {/* Another mood begins its movement from the start. */}
      <div key={shown} className="eye-body">
        <div className="eye-gaze">
          {(["left", "right"] as const).map((side) => (
            <span key={side} className="eye" data-side={side} style={posture(face[side])}>
              <span className="eye-glow" style={{ opacity: face.glow }} />
              <span className="eye-lid" hidden={face.shades}>
                <EyeDrawing glyph={face[side].glyph} shape={shape} />
              </span>
            </span>
          ))}
          {face.shades && <Shades id={id} />}
          {face.drip && <span className="eye-drip" data-kind={face.drip} />}
        </div>
        <span className="cheek" data-side="left" style={{ opacity: face.blush }} />
        <span className="cheek" data-side="right" style={{ opacity: face.blush }} />
        {face.mouth && (
          <span className="mouth" style={{ "--drop": face.drop } as CSSProperties}>
            <span ref={mouth} className="mouth-lips" data-glyph={face.mouth}>
              <MouthDrawing glyph={face.mouth} />
            </span>
          </span>
        )}
      </div>
    </div>
  );
}

const posture = ({ scaleX, scaleY, rotate, y }: Eye): CSSProperties => ({
  transform: `translateY(calc(${y}px * var(--size))) rotate(${rotate}deg) scale(${scaleX}, ${scaleY})`,
});

/** How long the eyes take to close and to open again when they become something else. */
const CLOSE_MS = 70;
const OPEN_MS = 260;
const CLOSED = "scaleY(0.08)";
const OPENING = [CLOSED, "scale(0.94, 1.14)", "scale(1.12, 0.9)", "none"];

/** Moves both lids. Where nothing can be animated, they stay open. */
function moveLids(
  root: RefObject<HTMLElement | null>,
  way: string[],
  timing: KeyframeAnimationOptions,
) {
  const frames = way.map((transform) => ({ transform }));
  for (const lid of root.current?.querySelectorAll(".eye-lid") ?? []) {
    lid.animate?.(frames, timing);
  }
}

/** The mood that shows. Eyes that become something else do so behind closed lids. */
function useShown(root: RefObject<HTMLElement | null>, mood: Mood, still: boolean): Mood {
  const [shown, setShown] = useState(mood);
  useEffect(() => {
    if (mood === shown) return;
    const [from, to] = [FACES[shown], FACES[mood]];
    const isOther =
      from.left.glyph !== to.left.glyph ||
      from.right.glyph !== to.right.glyph ||
      from.shades !== to.shades;
    // A fright does not wait for a blink.
    if (still || !isOther || to.left.glyph === "wide") return setShown(mood);
    moveLids(root, ["none", CLOSED], { duration: CLOSE_MS });
    const timer = setTimeout(() => {
      setShown(mood);
      requestAnimationFrame(() =>
        moveLids(root, OPENING, { duration: OPEN_MS, easing: "ease-out" }),
      );
    }, CLOSE_MS - 10);
    return () => clearTimeout(timer);
  }, [root, mood, shown, still]);
  return shown;
}

/** At irregular intervals, and sometimes twice. Eyes that are shut or wide with surprise do not. */
function useBlinking(root: RefObject<HTMLElement | null>, mood: Mood, still: boolean) {
  useEffect(() => {
    if (still || FACES[mood].gaze === null) return;
    const isTired = mood === "drowsy";
    let timer: number;
    const blink = () => {
      const isTwice = !isTired && Math.random() < 0.22;
      moveLids(root, ["none", CLOSED, "none"], {
        duration: isTired ? 900 : between(150, 220),
        iterations: isTwice ? 2 : 1,
        easing: "ease-in-out",
      });
      timer = window.setTimeout(blink, between(1800, isTired ? 3600 : 6200));
    };
    timer = window.setTimeout(blink, between(600, 2400));
    return () => window.clearTimeout(timer);
  }, [root, mood, still]);
}

/**
 * Short jumps with rests in between, as real eyes do. They stay near what Dex looks at, and follow
 * the pointer if it `watches` that.
 */
function useGaze(
  root: RefObject<HTMLElement | null>,
  mood: Mood,
  toward: Point | null,
  watches: boolean,
  still: boolean,
) {
  const [towardX, towardY] = [toward?.x, toward?.y];
  useEffect(() => {
    if (still) return;
    const { gaze } = FACES[mood];
    const go = (x: number, y: number) => {
      root.current?.style.setProperty("--gaze-x", x.toFixed(2));
      root.current?.style.setProperty("--gaze-y", y.toFixed(2));
    };
    const [atX, atY] = [(towardX ?? 0) * 4.5, (towardY ?? 0) * 2.4];
    if (!gaze || towardX !== undefined) go(atX, atY);
    let timer = 0;
    const look = () => {
      if (!gaze) return go(atX, atY);
      if (towardX !== undefined) go(atX + between(-0.6, 0.6), atY + between(-0.3, 0.3));
      else if (Math.random() < 0.35) go(0, 0);
      else {
        const y = between(-gaze.y, gaze.y);
        go(between(-gaze.x, gaze.x), mood === "thinking" ? -Math.abs(y) : y); // up, to think
      }
      timer = window.setTimeout(look, between(...gaze.rest) * 1000);
    };
    if (gaze) {
      const wait = towardX === undefined ? 0 : between(...gaze.rest) * 1000;
      timer = window.setTimeout(look, wait);
    }
    const follow = (pointer: Spot | null) => {
      window.clearTimeout(timer);
      const face = root.current?.getBoundingClientRect();
      if (!pointer || !face) return look();
      const x = pointer.x - face.x - face.width / 2;
      const y = pointer.y - face.y - face.height / 2;
      go((x / (Math.abs(x) + HALF_WAY.x)) * 5, (y / (Math.abs(y) + HALF_WAY.y)) * 3);
    };
    const stop = watches ? watchPointer(follow) : undefined;
    return () => {
      window.clearTimeout(timer);
      stop?.();
    };
  }, [root, mood, still, watches, towardX, towardY]);
}

/** Opens and closes the mouth to an uneven beat. */
function useTalking(mouth: RefObject<HTMLElement | null>, mood: Mood, still: boolean) {
  useEffect(() => {
    if (still || mood !== "speaking") return;
    let timer: number;
    const talk = () => {
      const open = between(0.25, 1.25);
      if (mouth.current) {
        mouth.current.style.transform = `scale(${(1.2 - open * 0.3).toFixed(2)}, ${open.toFixed(2)})`;
      }
      timer = window.setTimeout(talk, between(90, 190));
    };
    talk();
    return () => window.clearTimeout(timer);
  }, [mouth, mood, still]);
}
