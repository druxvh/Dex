import { AnimatePresence } from "motion/react";
import { useEffect, useReducer, useState } from "react";
import type { Position } from "../bindings/Position";
import type { Rect } from "../bindings/Rect";
import { ipc, onEvent } from "../lib/ipc";
import { type Look, lookStyle, PLAIN_LOOK } from "../lib/look";
import { Hands } from "./Hands";
import { Highlights } from "./Highlights";
import { initial, reduce } from "./model";
import { Notch, type Size } from "./Notch";

/** How long finished words stay readable. */
const LINGER_MS = 7000;
/** Problems need longer: they ask the user to do something. */
const PROBLEM_LINGER_MS = 14_000;
/** Space between the notch and the top of the screen, or the camera housing. */
const GAP = 6;
/** Space between the notch and the side of the screen. */
const SIDE = 14;
const JUSTIFY = { left: "flex-start", center: "center", right: "flex-end" };

/** The click-through window that covers the whole screen. */
export function Overlay() {
  const [overlay, change] = useReducer(reduce, initial);
  const [inset, setInset] = useState(0);
  const [size, setSize] = useState<Size | null>(null);
  const [look, setLook] = useState<Look>(PLAIN_LOOK);
  const { position } = look.appearance;
  const { active, state, lines, highlights, asking, problem } = overlay;

  useEffect(() => {
    const stop = onEvent((event) => {
      if (event.type === "appearance") {
        const { type: _, ...appearance } = event;
        setLook((current) => ({ ...current, appearance }));
        return;
      }
      change(event);
      // The main display may be another one since the last session.
      if (event.type === "session" && event.active) {
        ipc.overlayReady().then((now) => setInset(now.inset), console.error);
      }
    });
    ipc.overlayReady().then((start) => {
      setInset(start.inset);
      setLook(start.look);
      if (start.active) change({ type: "session", active: true });
    }, console.error);
    return stop;
  }, []);

  // Fold up after a quiet moment.
  const busy = state !== "idle" || asking !== null;
  const empty = lines.length === 0 && highlights.length === 0 && problem === null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: every new word restarts the wait
  useEffect(() => {
    if (busy || empty) return;
    const wait = problem ? PROBLEM_LINGER_MS : LINGER_MS;
    const timer = setTimeout(() => change({ type: "quiet" }), wait);
    return () => clearTimeout(timer);
  }, [busy, empty, problem, lines, highlights]);

  const visible = active || problem !== null;
  useEffect(() => {
    const area = visible && size ? covered(size, inset + GAP, position) : null;
    ipc.notchBounds(area).catch(console.error);
  }, [visible, size, inset, position]);

  return (
    <main className="fixed inset-0 overflow-hidden" style={lookStyle(look)}>
      <Highlights items={highlights} asking={asking} />
      {look.appearance.show_hands && <Hands work={overlay.work} />}
      <div
        className="absolute flex"
        style={{ top: inset + GAP, left: SIDE, right: SIDE, justifyContent: JUSTIFY[position] }}
      >
        <AnimatePresence>
          {visible && <Notch key="notch" overlay={overlay} look={look} onResize={setSize} />}
        </AnimatePresence>
      </div>
    </main>
  );
}

/** The part of the screen the notch and its glow cover, as fractions of the screen. */
export function covered({ width, height }: Size, from: number, position: Position): Rect {
  const margin = 48;
  const { innerWidth, innerHeight } = window;
  const room = innerWidth - width;
  const start = { left: SIDE, center: room / 2, right: room - SIDE }[position];
  const left = Math.max(0, start - margin);
  const top = Math.max(0, from - margin);
  const right = Math.min(innerWidth, start + width + margin);
  const bottom = Math.min(innerHeight, from + height + margin);
  return {
    x: left / innerWidth,
    y: top / innerHeight,
    width: Math.max(0, right - left) / innerWidth,
    height: Math.max(0, bottom - top) / innerHeight,
  };
}
