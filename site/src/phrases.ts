import { useCallback, useEffect, useReducer, useRef } from "react";
import type { Feeling } from "../../ui/src/bindings/Feeling";
import { type Change, initial, type Overlay, reduce } from "../../ui/src/overlay/model";

type Step = [wait: number, change: Change];
export type Phrase = { say: string; steps: Step[] };

const feels = (say: string, feeling: Feeling): Phrase => ({
  say,
  steps: [[0, { type: "feeling", feeling }]],
});

/** What a hand does to Dex that strokes it. */
export const STROKED: Record<"caress" | "rub", Step[]> = {
  caress: [[0, { type: "feeling", feeling: "petted" }]],
  rub: [[0, { type: "dizzy" }]],
};

/** Small talk, and what it does to Dex. The same events do it in the app. */
export const KIND: Phrase[] = [
  {
    say: "Hey Dex",
    steps: [
      [0, { type: "state", state: "idle" }],
      [0, { type: "hearing", text: "" }],
      [0, { type: "state", state: "listening" }],
      [2600, { type: "state", state: "idle" }],
    ],
  },
  feels("Hello", "greeted"),
  feels("Thanks", "thanked"),
  feels("Cool", "praised"),
  feels("Love you", "loved"),
  feels("You’re cute", "flattered"),
  feels("Haha", "amused"),
  feels("Yay!", "cheered"),
  feels("Good boy", "petted"),
  feels("Let’s dance", "danced"),
  feels("Boo!", "spooked"),
  feels("Bad Dex", "scolded"),
  feels("Good night", "dismissed"),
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
