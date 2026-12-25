import { useEffect, useState } from "react";
import type { AgentState } from "../bindings/AgentState";
import type { Point } from "../bindings/Point";
import type { Flash, Overlay } from "./model";

/** What the eyes express. The four states of the agent, and what is worth more than that. */
export type Mood =
  AgentState | Flash["mood"] | "pointing" | "asking" | "worried" | "drowsy" | "asleep";

/** How long a flash lasts. */
export const FLASH_MS: Record<Flash["mood"], number> = {
  waking: 1100,
  happy: 1700,
  startled: 750,
  focused: 900,
  called: 650,
  thanked: 1900,
  praised: 2300,
  loved: 2400,
};
const DROWSY_AFTER_MS = 45_000;
const ASLEEP_AFTER_MS = 120_000;

/** What each mood becomes when the user wants plain eyes. */
const PLAIN: Record<Mood, AgentState> = {
  idle: "idle",
  listening: "listening",
  thinking: "thinking",
  speaking: "speaking",
  waking: "idle",
  happy: "idle",
  startled: "idle",
  pointing: "idle",
  worried: "idle",
  drowsy: "idle",
  asleep: "idle",
  focused: "thinking",
  asking: "listening",
  called: "listening",
  thanked: "idle",
  praised: "idle",
  loved: "idle",
};

/** What the user has just done to Dex. It shows whatever else is going on. */
const TOUCHED: Mood[] = ["startled", "called", "thanked", "praised", "loved"];

/** The mood that follows from what is on screen, the most urgent first. */
export function moodOf(overlay: Overlay, flash: Flash["mood"] | null): Mood {
  if (overlay.asking) return "asking";
  if (flash && TOUCHED.includes(flash)) return flash;
  if (overlay.problem) return "worried";
  if (overlay.state === "listening") return "listening";
  if (flash) return flash;
  if (overlay.state !== "idle") return overlay.state;
  if (overlay.highlights.length > 0) return "pointing";
  return overlay.followUp ? "listening" : "idle";
}

/** Follows the overlay's mood over time: flashes pass, and a bored Dex falls asleep. */
export function useMood(overlay: Overlay, expressive: boolean): Mood {
  const [passed, setPassed] = useState(0);
  const [rest, setRest] = useState<"idle" | "drowsy" | "asleep">("idle");
  const { flash } = overlay;
  const current = flash && flash.id !== passed ? flash : null;
  const mood = moodOf(overlay, current?.mood ?? null);
  const idle = mood === "idle";

  useEffect(() => {
    if (!current) return;
    const timer = setTimeout(() => setPassed(current.id), FLASH_MS[current.mood]);
    return () => clearTimeout(timer);
  }, [current]);

  useEffect(() => {
    if (!idle) return;
    const drowsy = setTimeout(() => setRest("drowsy"), DROWSY_AFTER_MS);
    const asleep = setTimeout(() => setRest("asleep"), ASLEEP_AFTER_MS);
    return () => {
      clearTimeout(drowsy);
      clearTimeout(asleep);
      setRest("idle");
    };
  }, [idle]);

  if (!expressive) return PLAIN[mood];
  return idle ? rest : mood;
}

/** What Dex looks at, as a fraction of the screen, or null if it may look around. */
export function lookedAt({ asking, highlights, flash }: Overlay, mood: Mood): Point | null {
  if (mood === "asking") return asking && "at" in asking.action ? asking.action.at : null;
  if (mood === "focused") return flash?.at ?? null;
  const area = highlights.at(-1)?.area;
  if (!area || mood === "listening" || mood === "startled") return null;
  return { x: area.x + area.width / 2, y: area.y + area.height / 2 };
}
