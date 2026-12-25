import { useCallback, useEffect, useReducer, useRef } from "react";
import { initial, type Overlay, reduce } from "../../ui/src/overlay/model";
import type { Step } from "./scenes";

/** How long the notch keeps what it has said. */
const LINGER_MS = 5000;

/** A Dex for the page: what its notch shows, and a way to play something with it. */
export function useDex(): [Overlay, (steps: Step[]) => void] {
  const [overlay, change] = useReducer(reduce, initial);
  const timers = useRef<number[]>([]);

  const play = useCallback((steps: Step[]) => {
    for (const timer of timers.current) window.clearTimeout(timer);
    // A question from before has been answered by whoever goes on.
    change({ type: "session", active: true });
    let at = 0;
    timers.current = steps.map(([wait, next]) => {
      at += wait;
      return window.setTimeout(() => change(next), at);
    });
    timers.current.push(window.setTimeout(() => change({ type: "quiet" }), at + LINGER_MS));
  }, []);

  useEffect(() => {
    const timer = window.setTimeout(() => change({ type: "session", active: true }), 350);
    return () => {
      window.clearTimeout(timer);
      for (const pending of timers.current) window.clearTimeout(pending);
    };
  }, []);

  return [overlay, play];
}
