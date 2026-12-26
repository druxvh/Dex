import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { ipc, type Pane } from "./ipc";

/** Frames without a change after which an element counts as settled. */
const SETTLED = 24;

/**
 * Keeps the system's blurred glass right behind `element`, while it moves too. The glass is
 * not part of the page, so it has to be told where the element is in every frame.
 *
 * The element hangs from the top of its window, with `radius` on its lower corners only.
 */
export function useGlass(element: RefObject<HTMLElement | null>, radius: number, on: boolean) {
  const frame = useRef(0);
  const last = useRef("");

  // Anything that starts a movement renders first, so look for one after every render.
  useLayoutEffect(() => {
    if (!on) return;
    let calm = 0;
    const follow = () => {
      const pane = element.current && paneOf(element.current, radius);
      const now = JSON.stringify(pane);
      calm = now === last.current ? calm + 1 : 0;
      if (calm === 0) {
        last.current = now;
        ipc.setGlass(pane).catch(console.error);
      }
      frame.current = calm < SETTLED ? requestAnimationFrame(follow) : 0;
    };
    cancelAnimationFrame(frame.current);
    follow();
  });

  useEffect(() => {
    if (!on) return;
    return () => {
      cancelAnimationFrame(frame.current);
      last.current = "";
      ipc.setGlass(null).catch(console.error);
    };
  }, [on]);
}

/**
 * Where the glass behind an element goes right now, and how much of it shows, animations included.
 * All of its corners are round, so it begins above the window, where the upper ones are cut off.
 */
export function paneOf(element: HTMLElement, radius: number): Pane {
  const { x, y, width, height } = element.getBoundingClientRect();
  let opacity = 1;
  for (let at: Element | null = element; at; at = at.parentElement) {
    opacity *= Number(getComputedStyle(at).opacity);
  }
  const fine = (value: number) => Math.round(value * 4) / 4;
  return {
    x: fine(x),
    y: fine(y - radius),
    width: fine(width),
    height: fine(height + radius),
    radius,
    opacity: Math.round(opacity * 50) / 50,
  };
}
