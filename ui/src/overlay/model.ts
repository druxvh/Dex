import type { ActionRecord } from "../bindings/ActionRecord";
import type { AgentState } from "../bindings/AgentState";
import type { Cue } from "../bindings/Cue";
import type { Event } from "../bindings/Event";
import type { Feeling } from "../bindings/Feeling";
import type { Motion } from "../bindings/Motion";
import type { Point } from "../bindings/Point";
import type { Rect } from "../bindings/Rect";
import type { Speaker } from "../bindings/Speaker";

export type Line = { id: number; speaker: Speaker; text: string; done: boolean };
export type Highlight = { id: number; area: Rect; label: string | null };

/** Something that just happened, which shows in the eyes for a moment. */
export type Flash = {
  /** Grows with every flash, so two of the same kind in a row are two. */
  id: number;
  mood: "waking" | "happy" | "startled" | "focused" | "called" | "dizzy" | Feeling;
  /** Where on the screen it happened. */
  at: Point | null;
};

/** What Dex's hands are doing. */
export type Work = {
  /** What to mark now. Nothing once the hands are still. */
  at: "pointer" | "field" | null;
  /** The way the pointer takes, and how long. */
  glide: { from: Point; to: Point; millis: number } | null;
  /** Counts the clicks at the end of this way. */
  presses: number;
  field: Rect | null;
};

/** Everything the overlay draws. */
export type Overlay = {
  active: boolean;
  state: AgentState;
  /** The latest line of each speaker, oldest first. */
  lines: Line[];
  highlights: Highlight[];
  /** What the user has said so far, while they speak. Empty after the name alone. */
  hearing: string | null;
  /** Tasks that wait until the current one is done, the next one first. */
  tasks: string[];
  /** The user can go on without the name. */
  followUp: boolean;
  /** The action waiting for the user. */
  asking: ActionRecord | null;
  problem: string | null;
  work: Work | null;
  /** What Dex is doing to the desktop, in words. */
  doing: string | null;
  /** Why nothing happens for a moment, although nothing is wrong. */
  pause: string | null;
  flash: Flash | null;
  /** The current request was cut off, so its end is nothing to be happy about. */
  interrupted: boolean;
  /** Dex listens to what the Mac plays, which can take as long as a film. */
  hears: boolean;
  /** What scrolls by itself. */
  motion: Motion | null;
  /** Something has just begun to scroll, so the user should know what to say. */
  isNew: boolean;
};

/** Also what happens to Dex in the window itself. */
export type Change = Event | { type: "quiet" } | { type: "dizzy" };

export const initial: Overlay = {
  active: false,
  state: "idle",
  lines: [],
  highlights: [],
  hearing: null,
  tasks: [],
  followUp: false,
  asking: null,
  problem: null,
  work: null,
  doing: null,
  pause: null,
  flash: null,
  interrupted: false,
  hears: false,
  motion: null,
  isNew: false,
};

/** What there is to read: while the user speaks, that, and otherwise the conversation. */
export function readable({ lines, state, hearing }: Overlay): Line[] {
  if (state !== "listening" || hearing === null) return lines;
  // Right after its name there is nothing yet.
  if (hearing === "") return [];
  // It becomes the next line once it is complete, so its words can stay where they are.
  return [{ id: nextId(lines), speaker: "user", text: hearing, done: false }];
}

const nextId = (lines: Line[]) => (lines.at(-1)?.id ?? 0) + 1;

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
      const hearing = state === "listening" ? overlay.hearing : null;
      const interrupted = overlay.interrupted && state === "idle";
      const next = { ...overlay, state, hearing, interrupted };
      if (state === "idle") next.doing = null;
      const answered = overlay.state === "speaking" || overlay.state === "thinking";
      const well = answered && !overlay.interrupted && !overlay.problem;
      return state === "idle" && well ? flashed(next, "happy") : next;
    }
    case "hearing": {
      const next = { ...overlay, hearing: change.text, problem: null };
      // The first words after its name, or the name alone.
      return overlay.hearing === null ? flashed(next, "called") : next;
    }
    case "feeling":
      return flashed(overlay, change.feeling);
    case "dizzy":
      return flashed(overlay, "dizzy");
    case "queue":
      return { ...overlay, tasks: change.tasks };
    case "sound":
      return { ...overlay, hears: change.on };
    case "scrolls": {
      const { motion } = change;
      const begins = motion !== null && !overlay.motion;
      // What to say from now on is worth more than what was said.
      const lines = begins ? [] : overlay.lines;
      return { ...overlay, motion, lines, isNew: begins || (motion !== null && overlay.isNew) };
    }
    case "follow_up":
      return { ...overlay, followUp: change.open };
    case "caption":
      return caption(overlay, change.speaker, change.delta, change.done);
    case "action":
      return action(overlay, change);
    case "hands":
      return hands(overlay, change.cue);
    case "barge_in":
    case "killed":
      return flashed(
        { ...overlay, asking: null, highlights: [], work: null, doing: null, interrupted: true },
        "startled",
      );
    case "display":
      // They are fractions of the display that Dex has left.
      return { ...overlay, highlights: [], work: null };
    case "appearance":
    case "lookup":
    case "sheet":
    case "used":
      return overlay; // not something that happened to Dex
    case "problem":
      return { ...overlay, problem: change.message, doing: null };
    case "quiet":
      return { ...overlay, lines: [], highlights: [], problem: null, isNew: false };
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
  const line = { id: nextId(overlay.lines), speaker, text: delta, done };
  if (speaker === "user") {
    // A new request: whatever was pointed at belongs to the previous one.
    return { ...overlay, lines: [line], highlights: [], problem: null, doing: null };
  }
  const question = overlay.lines.findLast((earlier) => earlier.speaker === "user");
  return { ...overlay, lines: question ? [question, line] : [line], problem: null };
}

function hands(overlay: Overlay, cue: Cue): Overlay {
  const work = overlay.work ?? { at: null, glide: null, presses: 0, field: null };
  switch (cue.type) {
    case "glide": {
      const { from, to, millis } = cue;
      const glide = { from, to, millis };
      const next = { ...overlay, work: { ...work, at: "pointer" as const, glide, presses: 0 } };
      return flashed(next, "focused", to); // the eyes follow
    }
    case "press":
      return { ...overlay, work: { ...work, presses: work.presses + 1 } };
    case "typing":
      return { ...overlay, work: { ...work, at: cue.area && "field", field: cue.area } };
    case "rest":
      // Keeps the rest, so that the marks fade out where they are.
      return { ...overlay, work: overlay.work && { ...work, at: null } };
  }
}

function action(overlay: Overlay, record: ActionRecord): Overlay {
  if (record.status.type === "awaiting_approval") return { ...overlay, asking: record };
  const asking = overlay.asking?.id === record.id ? null : overlay.asking;
  if (record.status.type === "running") return { ...overlay, asking, doing: record.summary };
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
