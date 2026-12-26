import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Event } from "../bindings/Event";
import type { Position } from "../bindings/Position";
import { PLAIN_LOOK } from "../lib/look";
import { FLASH_MS } from "./mood";
import { Overlay } from "./Overlay";

const app = vi.hoisted(() => ({
  bounds: vi.fn(async (_area: unknown, _rest: unknown, _watches: boolean) => {}),
  send: (_: unknown) => {},
  hover: (_: boolean) => {},
  point: (_: { x: number; y: number }) => {},
  position: "center" as string,
  expressive: true,
}));
vi.mock("../lib/ipc", () => ({
  ipc: {
    overlayReady: async () => ({
      active: true,
      inset: 0,
      look: {
        ...PLAIN_LOOK,
        appearance: {
          ...PLAIN_LOOK.appearance,
          position: app.position as Position,
          expressive: app.expressive,
        },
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
  onPointer: (handle: (at: { x: number; y: number }) => void) => {
    app.point = handle;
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

/** Whether it wanted to know where the pointer is. */
const watches = () => app.bounds.mock.lastCall?.[2];
const mood = () => document.querySelector(".eyes")?.getAttribute("data-mood");

beforeEach(() => {
  app.bounds.mockClear();
  app.expressive = true;
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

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

it("watches the pointer only while there is nothing better to do", async () => {
  for (const position of ["left", "center"] as const) {
    await show(position);
    expect(watches(), position).toBe(true);
    send({ type: "state", state: "thinking" });
    expect(watches(), position).toBe(false);
    cleanup();
  }
  app.expressive = false;
  await show("center");
  expect(watches(), "a plain face looks at nothing").toBe(false);
});

it("likes to be stroked, but not too much", async () => {
  vi.useFakeTimers();
  await show("center");
  act(() => app.hover(true));
  const stroke = (times: number, every: number) => {
    for (let time = 0; time < times; time++) {
      act(() => {
        app.point({ x: time % 2 ? 0.52 : 0.48, y: 0.01 });
        vi.advanceTimersByTime(every);
      });
    }
    act(() => vi.advanceTimersByTime(100));
  };
  stroke(1, 200);
  expect(mood()).not.toBe("petted");
  stroke(6, 200);
  expect(mood()).toBe("petted");
  stroke(16, 60);
  expect(mood()).toBe("dizzy");
});

it("forgets the pointer when Dex gets busy", async () => {
  vi.useFakeTimers();
  await show("center");
  act(() => vi.advanceTimersByTime(FLASH_MS.waking));
  act(() => app.hover(true));
  expect(screen.getByText(/Ask Dex/)).toBeTruthy();
  // The window that would say that the pointer has left is gone now.
  send({ type: "state", state: "thinking" });
  send({ type: "state", state: "idle" });
  expect(document.querySelector(".notch")?.getAttribute("data-form")).not.toBe("open");
});
