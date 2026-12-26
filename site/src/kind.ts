import { useCallback, useEffect, useReducer, useRef } from "react";
import { type Change, initial, type Overlay, reduce } from "../../ui/src/overlay/model";

type Step = [wait: number, change: Change];

/** Small talk, and what it does to Dex. The same events do it in the app. */
export const KIND: { say: string; steps: Step[] }[] = [
  {
    say: "Hey Dex",
    steps: [
      [0, { type: "state", state: "idle" }],
      [0, { type: "hearing", text: "" }],
      [0, { type: "state", state: "listening" }],
      [2600, { type: "state", state: "idle" }],
    ],
  },
  { say: "Thanks", steps: [[0, { type: "feeling", feeling: "thanked" }]] },
  { say: "Cool", steps: [[0, { type: "feeling", feeling: "praised" }]] },
  { say: "Love you", steps: [[0, { type: "feeling", feeling: "loved" }]] },
];

/** A Dex for the page, and a way to make something happen to it. */
export function useDex(): [Overlay, (steps: Step[]) => void] {
  const [overlay, change] = useReducer(reduce, { ...initial, active: true });
  const timers = useRef<number[]>([]);
  const stop = useCallback(() => {
    for (const timer of timers.current) window.clearTimeout(timer);
  }, []);
  const play = useCallback(
    (steps: Step[]) => {
      stop();
      let at = 0;
      timers.current = steps.map(([wait, next]) => {
        at += wait;
        return window.setTimeout(() => change(next), at);
      });
    },
    [stop],
  );
  useEffect(() => stop, [stop]);
  return [overlay, play];
}
