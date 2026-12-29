import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { PLAIN_LOOK } from "../lib/look";
import { type Change, initial, reduce } from "./model";
import { isFree, isQuiet, Notch } from "./Notch";
import { covered } from "./Overlay";

vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    disconnect() {}
  },
);
afterEach(cleanup);

/** Shows what is left after these things have happened. */
function show(changes: Change[], near = false, look = PLAIN_LOOK) {
  const overlay = changes.reduce(reduce, { ...initial, active: true });
  cleanup();
  const { container } = render(<Notch overlay={overlay} look={look} near={near} />);
  const form = container.querySelector(".notch")?.getAttribute("data-form");
  return { form, text: container.textContent, overlay };
}
const state = (state: "listening" | "thinking" | "speaking" | "idle"): Change => ({
  type: "state",
  state,
});
const say = (speaker: "user" | "agent", delta: string): Change => ({
  type: "caption",
  speaker,
  delta,
  done: true,
});

it("is small and calm at rest", () => {
  expect(show([])).toMatchObject({ form: "rest", text: "dex" });
  const appearance = { ...PLAIN_LOOK.appearance, show_name: false };
  expect(show([], false, { ...PLAIN_LOOK, appearance }).text).toBe("");
});

it("says what a click does once the pointer is on it", () => {
  expect(show([], true)).toMatchObject({ form: "open", text: "Ask Dex ⌥ D" });
  // What is going on is worth more.
  expect(show([state("thinking")], true).text).toBe("Thinking");
});

it("says in words what Dex is doing", () => {
  expect(show([{ type: "hearing", text: "" }, state("listening")]).text).toBe("Listening");
  const heard = show([{ type: "hearing", text: "open Mail" }, state("listening")]);
  expect(heard.text?.replace(/\s+/g, " ")).toContain("Listeningopen Mail");
  const click: Change = {
    type: "action",
    id: 1,
    action: { type: "clear_overlay" },
    summary: "Click “Send”",
    status: { type: "running" },
  };
  expect(show([say("user", "send it"), state("thinking"), click]).text).toContain(
    "Click “Send”Esc",
  );
  // Its own words are enough.
  const spoken = show([state("thinking"), click, state("speaking"), say("agent", "Sent.")]);
  expect(spoken.text).toBe("Sent.");
});

it("shows the words without captions, but not what was said", () => {
  const appearance = { ...PLAIN_LOOK.appearance, show_captions: false };
  const look = { ...PLAIN_LOOK, appearance };
  expect(show([say("user", "secret"), state("thinking")], false, look).text).toBe("Thinking");
});

it("shows for as long as Dex listens to what is playing", () => {
  const { form, overlay } = show([{ type: "sound", on: true }]);
  screen.getByRole("img", { name: "Listening to what is playing" });
  expect(form).toBe("rest");
  expect(isQuiet(overlay)).toBe(false);
  // Other things go on meanwhile.
  show([{ type: "sound", on: true }, state("thinking"), state("idle")]);
  screen.getByRole("img", { name: "Listening to what is playing" });
  for (const end of [
    { type: "sound", on: false },
    { type: "session", active: false },
  ] as const) {
    show([{ type: "sound", on: true }, end]);
    expect(screen.queryByRole("img", { name: "Listening to what is playing" })).toBeNull();
  }
});

it("shows what scrolls, and what to say about it", () => {
  const page: Change = { type: "scrolls", motion: { type: "page", speed: 30 } };
  const first = show([page]);
  expect(first.form).toBe("open");
  expect(first.text).toBe("Say faster, slower, back or stop");
  // What the user has just said would be in its place.
  const said = show([say("user", "endless scroll"), state("thinking"), page, state("idle")]);
  expect(said.text).toBe("Say faster, slower, back or stop");
  // Everybody knows that after a while, or can ask with the pointer.
  const later = show([page, { type: "quiet" }]);
  expect(later).toMatchObject({ form: "rest", text: "dex" });
  screen.getByRole("img", { name: "Scrolling" });
  expect(isQuiet(later.overlay)).toBe(false);
  // It goes on for a long time, and the notch can be clicked meanwhile.
  expect(isFree(later.overlay)).toBe(true);
  expect(show([page, { type: "quiet" }], true).text).toContain("faster");
  const faster: Change = { type: "scrolls", motion: { type: "page", speed: 60 } };
  expect(show([page, { type: "quiet" }, faster]).text).toBe("dex");

  const feed: Change = { type: "scrolls", motion: { type: "feed" } };
  expect(show([feed]).text).toBe("Say next, back or stop");
  show([feed, { type: "quiet" }]);
  screen.getByRole("img", { name: "Going on after each video" });
  const end = show([page, { type: "scrolls", motion: null }]);
  expect(isQuiet(end.overlay)).toBe(true);
});

it("points the arrows where the page goes", () => {
  const arrows = (speed: number) => {
    show([{ type: "scrolls", motion: { type: "page", speed } }]);
    return screen.getByRole("img", { name: "Scrolling" });
  };
  expect(arrows(30).dataset.back).toBe("false");
  expect(arrows(-30).dataset.back).toBe("true");
  const lasts = (speed: number) =>
    Number.parseFloat(arrows(speed).style.getPropertyValue("--lasts"));
  expect(lasts(120)).toBeLessThan(lasts(30));
  expect(lasts(960)).toBe(350); // anything shorter flickers
});

it("puts a question before everything else", () => {
  const ask: Change = {
    type: "action",
    id: 2,
    action: { type: "quit_app", name: "Mail" },
    summary: "Quit Mail",
    status: { type: "awaiting_approval", reason: "always_ask" },
  };
  show([{ type: "problem", message: "Oops" }, ask], true);
  expect(screen.getByRole("alert").textContent).toContain("Quit Mail?");
});

it("can only be clicked while nothing is going on", () => {
  expect(isQuiet(show([]).overlay)).toBe(true);
  for (const change of [state("thinking"), say("agent", "Hi"), { type: "follow_up", open: true }]) {
    expect(isQuiet(show([change as Change]).overlay)).toBe(false);
  }
});

it("knows which part of the screen it covers", () => {
  const [size, screen] = [
    { width: 100, height: 30 },
    { width: 1000, height: 600 },
  ];
  expect(covered(size, "center", screen, 0)).toEqual({ x: 0.45, y: 0, width: 0.1, height: 0.05 });
  const lit = covered(size, "left", screen, 48);
  expect(lit.x).toBe(0);
  expect(lit.width).toBeCloseTo((14 + 100 + 48) / 1000);
  expect(covered(size, "right", screen, 48)).toMatchObject({ x: (1000 - 14 - 100 - 48) / 1000 });
});
