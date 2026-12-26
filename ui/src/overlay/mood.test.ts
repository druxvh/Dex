import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { type Change, initial, type Overlay, reduce } from "./model";
import { FLASH_MS, lookedAt, moodOf, useMood } from "./mood";

const play = (changes: Change[], from: Overlay = initial) => changes.reduce(reduce, from);
const asking: Change = {
  type: "action",
  id: 1,
  action: {
    type: "click",
    at: { x: 0.9, y: 0.4 },
    button: "left",
    double: false,
    name: null,
    into: false,
  },
  summary: "Click “Delete”",
  status: { type: "awaiting_approval", reason: "risky_target" },
};

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const follow = (start: Overlay, expressive = true) =>
  renderHook(({ overlay }) => useMood(overlay, expressive), { initialProps: { overlay: start } });
const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));

it("lets a question win over everything else", () => {
  const overlay = play([{ type: "problem", message: "Oops" }, asking]);
  expect(moodOf(overlay, "happy")).toBe("asking");
  expect(lookedAt(overlay, "asking")).toEqual({ x: 0.9, y: 0.4 });
});

it("wakes up, gets bored, falls asleep, and is back at once", () => {
  const { result, rerender } = follow(play([{ type: "session", active: true }]));
  expect(result.current).toBe("waking");
  pass(FLASH_MS.waking);
  expect(result.current).toBe("idle");
  pass(45_000);
  expect(result.current).toBe("drowsy");
  pass(75_000);
  expect(result.current).toBe("asleep");
  rerender({ overlay: play([{ type: "state", state: "listening" }]) });
  expect(result.current).toBe("listening");
  rerender({ overlay: initial });
  expect(result.current).toBe("idle");
});

it("goes to sleep after a good night, and wakes up when it is called", () => {
  const { result, rerender } = follow(initial);
  let overlay = play([{ type: "feeling", feeling: "dismissed" }]);
  rerender({ overlay });
  expect(result.current).toBe("dismissed");
  pass(FLASH_MS.dismissed);
  expect(result.current).toBe("asleep");
  overlay = play([{ type: "hearing", text: "" }], overlay);
  rerender({ overlay });
  expect(result.current).toBe("called");
  pass(FLASH_MS.called);
  expect(result.current, "it is awake again").toBe("idle");
});

it("has little habits while nothing is going on", () => {
  const { result } = follow(initial);
  const seen = new Set<string>();
  for (let second = 0; second < 44; second++) {
    seen.add(result.current);
    pass(1000);
  }
  seen.delete("idle");
  expect(seen.size).toBeGreaterThan(0);
  for (const mood of seen) expect(["winking", "humming"]).toContain(mood);
});

it("looks up when the pointer comes, unless it is busy", () => {
  expect(moodOf(initial, null, true)).toBe("curious");
  expect(moodOf(play([{ type: "state", state: "thinking" }]), null, true)).toBe("thinking");
});

it("perks up at its name, and enjoys kind words whatever it is doing", () => {
  const { result, rerender } = follow(initial);
  const called = play([
    { type: "hearing", text: "" },
    { type: "state", state: "listening" },
  ]);
  rerender({ overlay: called });
  expect(result.current).toBe("called");
  pass(FLASH_MS.called);
  expect(result.current).toBe("listening");
  // More words are not another call.
  expect(play([{ type: "hearing", text: "open" }], called).flash).toEqual(called.flash);

  let overlay = play([{ type: "state", state: "thinking" }], called);
  for (const feeling of ["thanked", "praised", "loved", "amused", "scolded", "danced"] as const) {
    overlay = play([{ type: "feeling", feeling }], overlay);
    rerender({ overlay });
    expect(result.current).toBe(feeling);
    pass(FLASH_MS[feeling]);
    expect(result.current).toBe("thinking");
  }
  expect(moodOf(play([asking]), "loved")).toBe("asking");
});

it("shows only the four states when the user wants plain eyes", () => {
  const { result, rerender } = follow(play([{ type: "session", active: true }]), false);
  expect(result.current).toBe("idle");
  pass(300_000);
  expect(result.current).toBe("idle");
  rerender({ overlay: play([asking]) });
  expect(result.current).toBe("listening");
});
