import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { PLAIN_LOOK } from "../lib/look";
import { Box } from "./Box";
import { type Host, useBox } from "./useBox";

vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    disconnect() {}
  },
);

const copied = vi.fn<(text: string) => void>();
const asked = vi.fn<(text: string) => void>();
const closed = vi.fn<() => void>();
let refused: string | null = null;

/** Searches that take their time, until they are let go. */
let slow: ((go: () => void) => void) | null = null;

const host: Host = {
  findApps: async (text) => {
    if (slow) await new Promise<void>(slow);
    return ["Safari", "Mail", "Maps", "Music"]
      .filter((name) => name.toLowerCase().startsWith(text.toLowerCase()))
      .map((name) => ({ name, icon: null }));
  },
  copy: async (text) => copied(text),
  ask: async (text) => {
    asked(text);
    if (refused) throw refused;
  },
  close: closed,
};

let refresh = () => {};

function Shown() {
  const box = useBox(host);
  refresh = box.refresh;
  return <Box box={box} look={PLAIN_LOOK} open />;
}

beforeEach(() => {
  copied.mockClear();
  asked.mockClear();
  closed.mockClear();
  refused = null;
  slow = null;
  render(<Shown />);
});
afterEach(cleanup);

const field = () => screen.getByRole<HTMLInputElement>("combobox");
const type = (text: string) => fireEvent.change(field(), { target: { value: text } });
const press = (key: string, more = {}) => fireEvent.keyDown(field(), { key, ...more });
const picked = () => screen.getByRole("option", { selected: true });

it("works something out while people type, and Enter copies it", async () => {
  type("15% of 240");
  expect(picked().getAttribute("aria-label")).toBe("15% of 240: 36");
  press("Enter");
  await screen.findByText("Copied");
  expect(copied).toHaveBeenCalledWith("36");
  expect(asked).not.toHaveBeenCalled();
  await waitFor(() => expect(closed).toHaveBeenCalled(), { timeout: 1_500 });
});

it("still asks Dex, with the arrow or with the command key", () => {
  type("15% of 240");
  press("ArrowDown");
  press("Enter");
  expect(asked).toHaveBeenLastCalledWith("15% of 240");
  type("what is 2+2");
  press("Enter", { metaKey: true });
  expect(asked).toHaveBeenLastCalledWith("what is 2+2");
  expect(copied).not.toHaveBeenCalled();
});

it("opens an application by the beginning of its name", async () => {
  type("open saf");
  await screen.findByText("Safari");
  expect(picked().textContent).toContain("Safari");
  press("Enter");
  expect(asked).toHaveBeenCalledWith("open Safari");
});

it("does more with a line in a menu", async () => {
  type("saf");
  await screen.findByText("Safari");
  press("k", { metaKey: true });
  expect(screen.getAllByRole("menuitem").map(({ textContent }) => textContent)).toEqual([
    "Open Safari↵",
    "Quit Safari",
  ]);
  press("ArrowUp"); // around the end
  press("Enter");
  expect(asked).toHaveBeenCalledWith("quit Safari");
});

it("goes back one step at a time", () => {
  type("#ff8800");
  press("k", { metaKey: true });
  press("Escape");
  expect(field().value).toBe("#ff8800");
  press("Escape");
  expect(field().value).toBe("");
  expect(closed).not.toHaveBeenCalled();
  press("Escape");
  expect(closed).toHaveBeenCalled();
});

it("keeps a request that did not get through, and says why", async () => {
  refused = "Dex did not start";
  type("reply to Anna");
  press("Enter");
  expect((await screen.findByRole("alert")).textContent).toBe("Dex did not start");
  expect(field().value).toBe("reply to Anna");
});

it("lets an example fill the field", () => {
  const [first] = screen.getAllByRole("option");
  press("Enter");
  expect(field().value).toBe(first?.textContent?.replace("Sums", ""));
});

it("leaves the Enter alone that completes a character", () => {
  type("日本");
  act(() => {
    field().dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true }),
    );
  });
  expect(asked).not.toHaveBeenCalled();
});

it("rolls again without typing", () => {
  type("random 1-999999999");
  const before = picked().getAttribute("aria-label");
  press("r", { metaKey: true });
  expect(picked().getAttribute("aria-label")).not.toBe(before);
});

it("does not open what no longer fits while it still searches", async () => {
  type("m");
  await screen.findByText("Mail");
  slow = () => {};
  type("music");
  expect(picked().textContent).toContain("Music");
  type("musics");
  press("Enter");
  expect(asked).toHaveBeenCalledWith("musics");
});

it("stays open for whoever types on after copying", async () => {
  type("15% of 240");
  press("c", { metaKey: true });
  await screen.findByText("Copied");
  type("20% of 240");
  await new Promise((done) => setTimeout(done, 800));
  expect(closed).not.toHaveBeenCalled();
});

it("tells the time of now when it opens again", () => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-17T12:00:00Z") });
  type("time in utc");
  const before = picked().getAttribute("aria-label");
  vi.setSystemTime(new Date("2026-11-17T13:30:00Z"));
  act(() => refresh());
  expect(picked().getAttribute("aria-label")).not.toBe(before);
  vi.useRealTimers();
});
