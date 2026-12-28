import { AnimatePresence } from "motion/react";
import { useEffect, useReducer, useState } from "react";
import type { Position } from "../bindings/Position";
import type { Rect } from "../bindings/Rect";
import { ipc, onEvent, onHover, onPointer } from "../lib/ipc";
import { type Look, lookStyle, PLAIN_LOOK } from "../lib/look";
import { movePointer, useStrokes } from "../lib/pointer";
import { Hands } from "./Hands";
import { Highlights } from "./Highlights";
import { initial, reduce } from "./model";
import { isQuiet, Notch, type Size } from "./Notch";

/** How long finished words stay readable. */
const LINGER_MS = 7000;
/** Problems need longer: they ask the user to do something. */
const PROBLEM_LINGER_MS = 14_000;
/** Space between the notch and the side of the screen. */
export const SIDE = 14;
const JUSTIFY = { left: "flex-start", center: "center", right: "flex-end" };

/** The click-through window that covers the whole screen. */
export function Overlay() {
  const [overlay, change] = useReducer(reduce, initial);
  const [inset, setInset] = useState(0);
  const [size, setSize] = useState<Size | null>(null);
  const [screen, setScreen] = useState(measured);
  const [look, setLook] = useState<Look>(PLAIN_LOOK);
  const { position } = look.appearance;
  const [near, setNear] = useState(false);
  /** Counts the times that Dex went to another display, which can be just as large. */
  const [moves, setMoves] = useState(0);
  const { active, state, lines, highlights, asking, problem, isNew } = overlay;
  // The camera is in the middle. Beside it there is only the menu bar.
  const housing = position === "center" ? inset : 0;

  useEffect(() => {
    const stop = onEvent((event) => {
      if (event.type === "appearance") {
        const { type: _, ...appearance } = event;
        setLook((current) => ({ ...current, appearance }));
        return;
      }
      change(event);
      if (event.type === "display") setMoves((before) => before + 1);
      // The display may be another one from now on, with or without a camera housing.
      if (event.type === "display" || (event.type === "session" && event.active)) {
        ipc.overlayReady().then((now) => setInset(now.inset), console.error);
      }
    });
    ipc.overlayReady().then((start) => {
      setInset(start.inset);
      setLook(start.look);
      if (start.active) change({ type: "session", active: true });
    }, console.error);
    const measure = () => setScreen(measured());
    window.addEventListener("resize", measure);
    return () => {
      stop();
      window.removeEventListener("resize", measure);
    };
  }, []);

  // Fold up after a quiet moment.
  const busy = state !== "idle" || asking !== null;
  const empty = lines.length === 0 && highlights.length === 0 && problem === null && !isNew;
  // biome-ignore lint/correctness/useExhaustiveDependencies: every new word restarts the wait
  useEffect(() => {
    if (busy || empty) return;
    const wait = problem ? PROBLEM_LINGER_MS : LINGER_MS;
    const timer = setTimeout(() => change({ type: "quiet" }), wait);
    return () => clearTimeout(timer);
  }, [busy, empty, problem, lines, highlights, isNew]);

  const visible = active || problem !== null;
  // While Dex works, clicks have to go through: some of them are its own. And on the left and the
  // right, they belong to the menus and icons of the system under the notch.
  const hasTime = active && isQuiet(overlay);
  const rests = hasTime && position === "center";
  const watches = hasTime && look.appearance.expressive;
  // biome-ignore lint/correctness/useExhaustiveDependencies: the bounds are those on this display
  useEffect(() => {
    const area = visible && size ? covered(size, position, screen, GLOW) : null;
    const rest = rests && size ? covered(size, position, screen, 0) : null;
    ipc.notchBounds(area, rest, watches).catch(console.error);
  }, [visible, rests, watches, size, position, screen, moves]);
  useEffect(() => onHover(setNear), []);
  useEffect(
    () =>
      onPointer(({ x, y }) => movePointer({ x: x * window.innerWidth, y: y * window.innerHeight })),
    [],
  );
  useStrokes(near && watches, (kind) =>
    change(kind === "rub" ? { type: "dizzy" } : { type: "feeling", feeling: "petted" }),
  );
  // What says that the pointer has left is gone when Dex gets busy.
  useEffect(() => {
    if (!rests) setNear(false);
  }, [rests]);

  return (
    <main className="fixed inset-0 overflow-hidden" style={lookStyle(look)}>
      <Highlights items={highlights} asking={asking} />
      {look.appearance.show_hands && <Hands work={overlay.work} />}
      <div
        className="absolute flex"
        style={{ top: 0, left: SIDE, right: SIDE, justifyContent: JUSTIFY[position] }}
      >
        <AnimatePresence>
          {visible && (
            <Notch
              key="notch"
              overlay={overlay}
              look={look}
              onResize={setSize}
              near={near && rests}
              inset={housing}
            />
          )}
        </AnimatePresence>
      </div>
    </main>
  );
}

const measured = (): Size => ({ width: window.innerWidth, height: window.innerHeight });

/** How far the light of the notch reaches. */
const GLOW = 48;

/** The part of the screen that the notch covers, with a margin, as fractions of the screen. */
export function covered(
  { width, height }: Size,
  position: Position,
  screen: Size,
  margin: number,
): Rect {
  const room = screen.width - width;
  const start = { left: SIDE, center: room / 2, right: room - SIDE }[position];
  const left = Math.max(0, start - margin);
  const right = Math.min(screen.width, start + width + margin);
  return {
    x: left / screen.width,
    y: 0,
    width: Math.max(0, right - left) / screen.width,
    height: Math.min(1, (height + margin) / screen.height),
  };
}
