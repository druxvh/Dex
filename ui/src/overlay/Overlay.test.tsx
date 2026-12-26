import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Event } from "../bindings/Event";
import type { Position } from "../bindings/Position";
import { PLAIN_LOOK } from "../lib/look";
import { Overlay } from "./Overlay";

const app = vi.hoisted(() => ({
  bounds: vi.fn(async (_area: unknown, _rest: unknown) => {}),
  send: (_: unknown) => {},
  hover: (_: boolean) => {},
  position: "center" as string,
}));
vi.mock("../lib/ipc", () => ({
  ipc: {
    overlayReady: async () => ({
      active: true,
      inset: 0,
      look: {
        ...PLAIN_LOOK,
        appearance: { ...PLAIN_LOOK.appearance, position: app.position as Position },
      },
    }),
    notchBounds: app.bounds,
    setGlass: async () => {},
  },
  onEvent: (handle: (event: Event) => void) => {
    app.send = handle as (event: unknown) => void;
    return () => {};
  },
  onHover: (handle: (isNear: boolean) => void) => {
    app.hover = handle;
    return () => {};
  },
}));
vi.stubGlobal(
  "ResizeObserver",
  class {
    constructor(private readonly tell: () => void) {}
    observe() {
      this.tell();
    }
    disconnect() {}
  },
);

const send = (event: Event) => act(() => app.send(event));
/** Where the notch could be clicked, the last time that the app was told. */
const rest = () => app.bounds.mock.lastCall?.[1];
const show = async (position: Position) => {
  app.position = position;
  await act(async () => void render(<Overlay />));
};

beforeEach(() => app.bounds.mockClear());
afterEach(cleanup);

it("can be clicked in the middle, while it rests", async () => {
  await show("center");
  expect(rest()).not.toBeNull();
  send({ type: "state", state: "thinking" });
  expect(rest()).toBeNull();
});

it("leaves the menus and icons on the sides to the system", async () => {
  for (const position of ["left", "right"] as const) {
    await show(position);
    expect(app.bounds.mock.lastCall?.[0], position).not.toBeNull();
    expect(rest(), position).toBeNull();
    cleanup();
  }
});

it("is placed again on a display that is just as large", async () => {
  await show("center");
  const before = app.bounds.mock.calls.length;
  send({ type: "display", id: 2 });
  expect(app.bounds.mock.calls.length).toBeGreaterThan(before);
  expect(rest()).not.toBeNull();
});

it("forgets the pointer when Dex gets busy", async () => {
  await show("center");
  act(() => app.hover(true));
  expect(screen.getByText(/Ask Dex/)).toBeTruthy();
  // The window that would say that the pointer has left is gone now.
  send({ type: "state", state: "thinking" });
  send({ type: "state", state: "idle" });
  expect(document.querySelector(".notch")?.getAttribute("data-form")).not.toBe("open");
});
