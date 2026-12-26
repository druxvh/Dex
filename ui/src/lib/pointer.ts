import { useEffect, useRef } from "react";

/** A spot on the page, in pixels from its upper left corner. */
export type Spot = { x: number; y: number };
type Watcher = (at: Spot | null) => void;

/** How long a pointer that lies still is interesting. */
const BORED_MS = 2500;

const watchers = new Set<Watcher>();
let bored: ReturnType<typeof setTimeout> | undefined;

/** Tells every face on the page where the pointer is now. */
export function movePointer(at: Spot): void {
  for (const watch of watchers) watch(at);
  clearTimeout(bored);
  bored = setTimeout(() => {
    for (const watch of watchers) watch(null);
  }, BORED_MS);
}

/** Calls `watch` whenever the pointer moves, and with null once it has been still for a while. */
export function watchPointer(watch: Watcher): () => void {
  watchers.add(watch);
  return () => void watchers.delete(watch);
}

/** Lets every face on this page watch the pointer. In the app, the overlay hears of it instead. */
export function usePagePointer(): void {
  useEffect(() => {
    const pass = ({ clientX, clientY }: PointerEvent) => movePointer({ x: clientX, y: clientY });
    window.addEventListener("pointermove", pass, { passive: true });
    return () => window.removeEventListener("pointermove", pass);
  }, []);
}

/** How far a stroke goes at least, in pixels. A hand that rests trembles less. */
const STROKE = 9;
/** Turns within so many milliseconds that make it a caress. */
const CARESS = { turns: 3, within: 1600 };
/** The same for what is too much of a good thing. */
const RUB = { turns: 11, within: 2200 };
/** How often it counts again while it goes on. */
const AGAIN_MS = 900;

/** Tells a hand that strokes something from one that passes by: it goes to and fro. */
export class Strokes {
  #turns: number[] = [];
  #edge: number | null = null;
  #heading = 0;
  #last = Number.NEGATIVE_INFINITY;

  /** Takes in where the hand is, and returns what that has become. */
  move(x: number, now: number): "caress" | "rub" | null {
    this.#edge ??= x;
    const way = x - this.#edge;
    const heading = Math.sign(way);
    if (heading === this.#heading) {
      this.#edge = x; // further in the same direction
      return null;
    }
    if (Math.abs(way) < STROKE) return null;
    if (this.#heading !== 0) this.#turns.push(now);
    [this.#heading, this.#edge] = [heading, x];
    this.#turns = this.#turns.filter((turn) => now - turn < RUB.within);
    if (this.#turns.length >= RUB.turns) {
      this.#turns = [];
      this.#last = now;
      return "rub";
    }
    const recent = this.#turns.filter((turn) => now - turn < CARESS.within);
    if (recent.length < CARESS.turns || now - this.#last < AGAIN_MS) return null;
    this.#last = now;
    return "caress";
  }
}

/** Notices when the pointer strokes what it is on. */
export function useStrokes(isOn: boolean, onStroke: (kind: "caress" | "rub") => void): void {
  const react = useRef(onStroke);
  react.current = onStroke;
  useEffect(() => {
    if (!isOn) return;
    const strokes = new Strokes();
    return watchPointer((at) => {
      const kind = at && strokes.move(at.x, performance.now());
      if (kind) react.current(kind);
    });
  }, [isOn]);
}
