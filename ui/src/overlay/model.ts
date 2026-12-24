import type { ActionRecord } from "../bindings/ActionRecord";
import type { AgentState } from "../bindings/AgentState";
import type { Event } from "../bindings/Event";
import type { Point } from "../bindings/Point";
import type { Rect } from "../bindings/Rect";
import type { Speaker } from "../bindings/Speaker";

export type Line = { id: number; speaker: Speaker; text: string; done: boolean };
export type Highlight = { id: number; area: Rect; label: string | null };

/** Something that just happened, which shows in the eyes for a moment. */
export type Flash = {
  /** Grows with every flash, so two of the same kind in a row are two. */
  id: number;
  mood: "waking" | "happy" | "startled" | "focused";
  /** Where on the screen it happened. */
  at: Point | null;
};

/** Everything the overlay draws. */
export type Overlay = {
  active: boolean;
  state: AgentState;
  /** The latest line of each speaker, oldest first. */
  lines: Line[];
  highlights: Highlight[];
  /** The action waiting for the user. */
  asking: ActionRecord | null;
  problem: string | null;
  /** Why nothing happens for a moment, although nothing is wrong. */
  pause: string | null;
  flash: Flash | null;
  /** The current request was cut off, so its end is nothing to be happy about. */
  interrupted: boolean;
};

export type Change = Event | { type: "quiet" };

export const initial: Overlay = {
  active: false,
  state: "idle",
  lines: [],
  highlights: [],
  asking: null,
  problem: null,
  pause: null,
  flash: null,
  interrupted: false,
};

/** Applies one thing that happened. */
export function reduce(overlay: Overlay, change: Change): Overlay {
  if (change.type === "waiting") {
    const { service, seconds } = change;
    const pause = `${service} asked for a short break. Dex goes on in ${seconds} s.`;
    return { ...overlay, pause };
  }
  // Whatever comes next, the wait is over.
  return apply(change.type === "appearance" ? overlay : { ...overlay, pause: null }, change);
}

function apply(overlay: Overlay, change: Exclude<Change, { type: "waiting" }>): Overlay {
  switch (change.type) {
    case "session": {
      const { flash, problem } = overlay;
      if (change.active) return flashed({ ...initial, flash, active: true }, "waking");
      // A problem can be the reason why the session ended, so it stays.
      return { ...initial, flash, problem };
    }
    case "state": {
      const { state } = change;
      const next = { ...overlay, state, interrupted: overlay.interrupted && state === "idle" };
      const answered = overlay.state === "speaking" || overlay.state === "thinking";
      const well = answered && !overlay.interrupted && !overlay.problem;
      return state === "idle" && well ? flashed(next, "happy") : next;
    }
    case "caption":
      return caption(overlay, change.speaker, change.delta, change.done);
    case "action":
      return action(overlay, change);
    case "barge_in":
    case "killed":
      return flashed({ ...overlay, asking: null, highlights: [], interrupted: true }, "startled");
    case "appearance":
      return overlay; // not something that happened to Dex
    case "problem":
      return { ...overlay, problem: change.message };
    case "quiet":
      return { ...overlay, lines: [], highlights: [], problem: null };
  }
}

function flashed(overlay: Overlay, mood: Flash["mood"], at: Point | null = null): Overlay {
  return { ...overlay, flash: { id: (overlay.flash?.id ?? 0) + 1, mood, at } };
}

function caption(overlay: Overlay, speaker: Speaker, delta: string, done: boolean): Overlay {
  const last = overlay.lines.at(-1);
  if (last && last.speaker === speaker && !last.done) {
    const line = { ...last, text: last.text + delta, done };
    return { ...overlay, lines: [...overlay.lines.slice(0, -1), line] };
  }
  if (delta === "") return overlay; // closes a line that was never opened
  const line = { id: (last?.id ?? 0) + 1, speaker, text: delta, done };
  if (speaker === "user") {
    // A new request: whatever was pointed at belongs to the previous one.
    return { ...overlay, lines: [line], highlights: [], problem: null };
  }
  const question = overlay.lines.findLast((earlier) => earlier.speaker === "user");
  return { ...overlay, lines: question ? [question, line] : [line], problem: null };
}

function action(overlay: Overlay, record: ActionRecord): Overlay {
  if (record.status.type === "awaiting_approval") return { ...overlay, asking: record };
  const asking = overlay.asking?.id === record.id ? null : overlay.asking;
  if (record.status.type !== "done") return { ...overlay, asking };
  switch (record.action.type) {
    case "annotate": {
      const { area, label } = record.action;
      const highlight = { id: record.id, area, label };
      return { ...overlay, asking, highlights: [...overlay.highlights, highlight] };
    }
    case "clear_overlay":
      return { ...overlay, asking, highlights: [] };
    default: {
      const at = "at" in record.action ? record.action.at : null;
      return flashed({ ...overlay, asking }, "focused", at);
    }
  }
}
