import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { PLAIN_LOOK } from "../lib/look";
import { Composer } from "./Composer";

const sendText = vi.hoisted(() => vi.fn<(text: string) => Promise<void>>());
vi.mock("../lib/ipc", () => ({
  ipc: {
    composerReady: async () => ({ active: true, inset: 0, look: PLAIN_LOOK }),
    findApps: async () => [],
    closeComposer: async () => {},
    setGlass: async () => {},
    sendText,
  },
}));
afterEach(cleanup);

const isOpen = () => document.querySelector(".box")?.getAttribute("data-open");

async function askWith(hasFocus: boolean) {
  await act(async () => void render(<Composer />));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  expect(isOpen()).toBe("true");
  sendText.mockRejectedValue("Keep it under 8000 characters");
  vi.spyOn(document, "hasFocus").mockReturnValue(hasFocus);
  const field = screen.getByRole("combobox");
  fireEvent.change(field, { target: { value: "write a long letter to my aunt" } });
  fireEvent.keyDown(field, { key: "Enter" });
  expect(isOpen()).toBe("false");
  await waitFor(() => expect(sendText).toHaveBeenCalled());
  await screen.findByText("Keep it under 8000 characters");
}

it("opens again if a request is refused right away", async () => {
  await askWith(true);
  expect(isOpen()).toBe("true");
});

it("stays folded if its window is gone by then", async () => {
  await askWith(false);
  expect(isOpen()).toBe("false");
});
