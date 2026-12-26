import { useEffect, useState } from "react";
import type { AgentState } from "../bindings/AgentState";
import type { Point } from "../bindings/Point";
import type { Flash, Overlay } from "./model";

/** What the face shows. The four states of the agent, and what is worth more than that. */
export type Mood =
  | AgentState
  | Flash["mood"]
  | "pointing"
  | "asking"
  | "worried"
  | "curious"
  | "winking"
  | "humming"
  | "drowsy"
  | "asleep";

/** How long a flash lasts. */
export const FLASH_MS: Record<Flash["mood"], number> = {
  waking: 1300,
  happy: 1700,
  startled: 850,
  focused: 900,
  called: 700,
  dizzy: 2600,
  thanked: 2200,
  praised: 2600,
  loved: 2600,
  greeted: 2000,
  flattered: 2800,
  petted: 1700,
  amused: 2000,
  cheered: 2600,
  scolded: 3000,
  dismissed: 2800,
  spooked: 1500,
  danced: 4000,
};
const DROWSY_AFTER_MS = 45_000;
const ASLEEP_AFTER_MS = 120_000;

/** What Dex does now and then while nothing is going on, and for how long. */
const PASTIMES: [Mood, number][] = [
  ["winking", 1000],
  ["humming", 2800],
];
const PASTIME_EVERY_MS: [number, number] = [12_000, 30_000];

/** What each mood becomes when the user wants a plain face. The others are `idle`. */
const PLAIN: Partial<Record<Mood, AgentState>> = {
  listening: "listening",
  thinking: "thinking",
  speaking: "speaking",
  focused: "thinking",
  asking: "listening",
  called: "listening",
};

/** What happens to Dex while it does something. All else that passes waits for its turn. */
const DURING_WORK: Mood[] = ["waking", "happy", "focused"];

/** The mood that follows from what is on screen, the most urgent first. */
export function moodOf(overlay: Overlay, flash: Flash["mood"] | null, near = false): Mood {
  if (overlay.asking) return "asking";
  // What the user has just done to Dex shows whatever else is going on.
  if (flash && !DURING_WORK.includes(flash)) return flash;
  if (overlay.problem) return "worried";
  if (overlay.state === "listening") return "listening";
  if (flash) return flash;
  if (overlay.state !== "idle") return overlay.state;
  if (overlay.highlights.length > 0) return "pointing";
  if (overlay.followUp) return "listening";
  return near ? "curious" : "idle";
}

/** Follows the overlay's mood over time: flashes pass, and a bored Dex falls asleep. */
export function useMood(overlay: Overlay, expressive: boolean, near = false): Mood {
  const [passed, setPassed] = useState(0);
  const [rest, setRest] = useState<Mood>("idle");
  const { flash } = overlay;
  const current = flash && flash.id !== passed ? flash : null;
  const mood = moodOf(overlay, current?.mood ?? null, near);
  const idle = mood === "idle";
  const isLeft = flash?.mood === "dismissed";

  useEffect(() => {
    if (!current) return;
    const timer = setTimeout(() => setPassed(current.id), FLASH_MS[current.mood]);
    return () => clearTimeout(timer);
  }, [current]);

  useEffect(() => {
    if (!idle) return;
    // Whoever says good night wants it to sleep.
    if (isLeft) setRest("asleep");
    const drowsy = isLeft ? undefined : setTimeout(() => setRest("drowsy"), DROWSY_AFTER_MS);
    const asleep = setTimeout(() => setRest("asleep"), ASLEEP_AFTER_MS);
    return () => {
      clearTimeout(drowsy);
      clearTimeout(asleep);
      setRest("idle");
    };
  }, [idle, isLeft]);

  // Now and then it winks or hums.
  useEffect(() => {
    if (!idle || !expressive || (rest !== "idle" && !PASTIMES.some(([one]) => one === rest)))
      return;
    const [least, most] = PASTIME_EVERY_MS;
    const [pastime, lasts] = PASTIMES[Math.floor(Math.random() * PASTIMES.length)] ?? ["idle", 0];
    const isPlaying = rest !== "idle";
    const wait = isPlaying ? lastsOf(rest) : least + Math.random() * (most - least);
    const timer = setTimeout(() => setRest(isPlaying || lasts === 0 ? "idle" : pastime), wait);
    return () => clearTimeout(timer);
  }, [idle, expressive, rest]);

  if (!expressive) return PLAIN[mood] ?? "idle";
  return idle ? rest : mood;
}

const lastsOf = (mood: Mood) => PASTIMES.find(([one]) => one === mood)?.[1] ?? 0;

/** What Dex looks at, as a fraction of the screen, or null if it may look around. */
export function lookedAt({ asking, highlights, flash }: Overlay, mood: Mood): Point | null {
  if (mood === "asking") return asking && "at" in asking.action ? asking.action.at : null;
  if (mood === "focused") return flash?.at ?? null;
  const area = highlights.at(-1)?.area;
  if (!area || !["pointing", "speaking", "thinking"].includes(mood)) return null;
  return { x: area.x + area.width / 2, y: area.y + area.height / 2 };
}
