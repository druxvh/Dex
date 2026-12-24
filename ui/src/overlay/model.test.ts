import { describe, expect, it } from "vitest";
import type { ActionRecord } from "../bindings/ActionRecord";
import { type Change, initial, type Overlay, reduce } from "./model";

const play = (changes: Change[], from: Overlay = initial) => changes.reduce(reduce, from);

const say = (speaker: "user" | "agent", delta: string, done = false): Change => ({
  type: "caption",
  speaker,
  delta,
  done,
});

const click = (status: ActionRecord["status"]): Change => ({
  type: "action",
  id: 7,
  action: { type: "click", at: { x: 0.5, y: 0.5 }, button: "left", double: false },
  summary: "Click “Delete”",
  status,
});

const highlight: Change = {
  type: "action",
  id: 3,
  action: { type: "annotate", area: { x: 0, y: 0, width: 0.1, height: 0.1 }, label: "Here" },
  summary: "Highlight “Here”",
  status: { type: "done" },
};

describe("transcript", () => {
  it("joins the pieces of a line and keeps the question above the answer", () => {
    const { lines } = play([
      say("user", "Where?", true),
      say("agent", "Up "),
      say("agent", "there"),
    ]);
    expect(lines.map(({ speaker, text }) => [speaker, text])).toEqual([
      ["user", "Where?"],
      ["agent", "Up there"],
    ]);
  });

  it("starts a new line after a finished one, with a key of its own", () => {
    const first = play([say("agent", "One."), say("agent", "", true)]);
    const second = play([say("agent", "Two.")], first);
    expect(second.lines.map((line) => line.text)).toEqual(["Two."]);
    expect(second.lines[0]?.id).not.toBe(first.lines[0]?.id);
  });

  it("ignores the end of a line that never began", () => {
    expect(play([say("agent", "", true)])).toEqual(initial);
  });
});

describe("a pause", () => {
  it("is explained until something happens", () => {
    const waiting = play([{ type: "waiting", service: "Gemini", seconds: 20 }]);
    expect(waiting.pause).toContain("Gemini");
    expect(play([say("agent", "Hi")], waiting).pause).toBeNull();
  });
});

describe("the hands", () => {
  const at = (x: number, y: number) => ({ x, y });
  const glide: Change = {
    type: "hands",
    cue: { type: "glide", from: at(0, 0), to: at(0.4, 0.6), millis: 200 },
  };
  const press: Change = { type: "hands", cue: { type: "press" } };
  const rest: Change = { type: "hands", cue: { type: "rest" } };

  it("are marked where they are, and only while they do something", () => {
    const pressed = play([glide, press]);
    expect(pressed.work).toMatchObject({ at: "pointer", presses: 1 });
    expect(pressed.flash).toMatchObject({ mood: "focused", at: at(0.4, 0.6) });
    const rested = play([rest], pressed);
    expect(rested.work).toMatchObject({ at: null, glide: { to: at(0.4, 0.6) } });
    expect(play([glide], rested).work).toMatchObject({ at: "pointer", presses: 0 });
    expect(play([{ type: "killed" }], pressed).work).toBeNull();
  });

  it("draw nothing for a shortcut, or for a field without a place", () => {
    expect(play([rest]).work).toBeNull();
    const typing: Change = { type: "hands", cue: { type: "typing", area: null } };
    expect(play([glide, typing]).work?.at).toBeNull();
  });
});

describe("actions", () => {
  it("say what is being done until Dex is idle", () => {
    const running = play([{ type: "state", state: "thinking" }, click({ type: "running" })]);
    expect(running.doing).toBe("Click “Delete”");
    expect(play([click({ type: "done" })], running).doing).toBe("Click “Delete”");
    expect(play([{ type: "state", state: "idle" }], running).doing).toBeNull();
  });

  it("asks until that action is settled", () => {
    const asked = play([click({ type: "awaiting_approval", reason: "risky_target" })]);
    expect(asked.asking?.id).toBe(7);
    expect(play([highlight], asked).asking?.id).toBe(7);
    expect(play([click({ type: "done" })], asked).asking).toBeNull();
    expect(play([{ type: "killed" }], asked).asking).toBeNull();
  });

  it("clears highlights when the user moves on", () => {
    const pointing = play([highlight]);
    expect(pointing.highlights).toHaveLength(1);
    expect(play([say("user", "Thanks", true)], pointing).highlights).toEqual([]);
    expect(play([{ type: "killed" }], pointing).highlights).toEqual([]);
  });
});

describe("flashes", () => {
  const states = (...names: ("thinking" | "speaking" | "idle" | "listening")[]): Change[] =>
    names.map((state) => ({ type: "state", state }));

  it("is happy after an answer, but not after being cut off", () => {
    expect(play(states("thinking", "speaking", "idle")).flash?.mood).toBe("happy");
    expect(play(states("listening", "idle")).flash).toBeNull();
    const cut = play([...states("speaking"), { type: "killed" }, ...states("idle")]);
    expect(cut.flash?.mood).toBe("startled");
    expect(play(states("thinking", "idle"), cut).flash?.mood).toBe("happy");
  });

  it("looks at what it clicks, and tells repeated clicks apart", () => {
    const once = play([click({ type: "done" })]);
    expect(once.flash).toMatchObject({ mood: "focused", at: { x: 0.5, y: 0.5 } });
    expect(play([click({ type: "done" })], once).flash?.id).not.toBe(once.flash?.id);
    expect(play([click({ type: "cancelled" })]).flash).toBeNull();
  });

  it("wakes up in every session", () => {
    const first = play([{ type: "session", active: true }]);
    const second = play(
      [
        { type: "session", active: false },
        { type: "session", active: true },
      ],
      first,
    );
    expect(second.flash?.mood).toBe("waking");
    expect(second.flash?.id).not.toBe(first.flash?.id);
  });
});

it("keeps the reason a session ended on screen", () => {
  const ended = play([
    { type: "session", active: true },
    { type: "problem", message: "Lost the connection" },
    { type: "session", active: false },
  ]);
  expect(ended).toMatchObject({ active: false, problem: "Lost the connection" });
  expect(play([{ type: "session", active: true }], ended).problem).toBeNull();
});
