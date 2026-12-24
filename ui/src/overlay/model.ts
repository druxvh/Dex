import type { ActionRecord } from "../bindings/ActionRecord";
import type { AgentState } from "../bindings/AgentState";
import type { Event } from "../bindings/Event";
import type { Rect } from "../bindings/Rect";
import type { Speaker } from "../bindings/Speaker";

export type Line = { id: number; speaker: Speaker; text: string; done: boolean };
export type Highlight = { id: number; area: Rect; label: string | null };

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
};

export type Change = Event | { type: "quiet" };

export const initial: Overlay = {
  active: false,
  state: "idle",
  lines: [],
  highlights: [],
  asking: null,
  problem: null,
};

/** Applies one thing that happened. */
export function reduce(overlay: Overlay, change: Change): Overlay {
  switch (change.type) {
    case "session":
      // A problem can be the reason why the session ended, so it stays.
      return { ...initial, active: change.active, problem: change.active ? null : overlay.problem };
    case "state":
      return { ...overlay, state: change.state };
    case "caption":
      return caption(overlay, change.speaker, change.delta, change.done);
    case "action":
      return action(overlay, change);
    case "barge_in":
    case "killed":
      return { ...overlay, asking: null, highlights: [] };
    case "problem":
      return { ...overlay, problem: change.message };
    case "quiet":
      return { ...overlay, lines: [], highlights: [], problem: null };
  }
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
    default:
      return { ...overlay, asking };
  }
}
