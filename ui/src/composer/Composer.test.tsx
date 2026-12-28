import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { PLAIN_LOOK } from "../lib/look";
import { Composer } from "./Composer";

vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    disconnect() {}
  },
);

const { sendText, answered, closed } = vi.hoisted(() => ({
  sendText: vi.fn<(text: string) => Promise<void>>(),
  answered: vi.fn<(id: number, say: string | null) => void>(),
  closed: vi.fn<() => void>(),
}));
vi.mock("../lib/ipc", () => ({
  ipc: {
    loadRates: async () => null,
    fitAnswer: async () => {},
    answered: async (id: number, say: string | null) => answered(id, say),
    composerReady: async () => ({ active: true, inset: 0, look: PLAIN_LOOK }),
    findApps: async () => [],
    closeComposer: async () => closed(),
    setGlass: async () => {},
    sendText,
  },
}));
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  answered.mockClear();
  closed.mockClear();
});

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

/** What Dex does when somebody asks something aloud. */
async function hear(text: string, id = 1) {
  const event = new CustomEvent("lookup", { detail: { id, text } });
  await act(async () => void window.dispatchEvent(event));
  await waitFor(() => expect(answered).toHaveBeenCalled());
}
const field = () => screen.getByRole<HTMLInputElement>("combobox");
const isForEyesOnly = () => document.querySelector(".box-rest") !== null;

it("shows an answer to what is asked aloud, and does not take the keyboard", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await hear("What is 47 times 19?", 7);
  expect(answered).toHaveBeenCalledWith(7, "That is 893.");
  await waitFor(() => expect(isOpen()).toBe("true"));
  expect(field().value).toBe("What is 47 times 19?");
  expect(document.activeElement).not.toBe(field());
  screen.getByRole("option", { name: "47 times 19: 893" });
  expect(screen.getAllByRole("option")).toHaveLength(1);
  expect(isForEyesOnly()).toBe(true);
  // React listens for the second name here, because jsdom knows no animations.
  for (const name of ["animationend", "webkitAnimationEnd"]) {
    fireEvent(document.querySelector(".box-rest") as Element, new Event(name, { bubbles: true }));
  }
  expect(isOpen()).toBe("false");
  await waitFor(() => expect(closed).toHaveBeenCalled());
});

it("becomes the box that a key opens once the user clicks on it", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await hear("2 + 2");
  await waitFor(() => expect(isForEyesOnly()).toBe(true));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  expect(isForEyesOnly()).toBe(false);
  expect(document.activeElement).toBe(field());
  expect(screen.getAllByRole("option")).toHaveLength(2);
});

it("shows what Dex says, also if it is left to chance", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await hear("pick a number between 1 and 999999999");
  const said = answered.mock.lastCall?.[1]?.replace(/\D/g, "");
  await waitFor(() => screen.getByRole("option", { name: `From 1 to 999999999: ${said}` }));
  answered.mockClear();
  await hear("password 20");
  expect(answered).toHaveBeenCalledWith(1, "Here it is.");
});

it("leaves everything else to Dex, and whoever types alone", async () => {
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await hear("write a poem", 3);
  expect(answered).toHaveBeenCalledWith(3, null);
  expect(isOpen()).toBe("false");

  answered.mockClear();
  focus.mockReturnValue(true);
  await act(async () => void window.dispatchEvent(new Event("focus")));
  fireEvent.change(field(), { target: { value: "write a long letter" } });
  await hear("2 + 2");
  expect(answered).toHaveBeenCalledWith(1, "That is 4.");
  expect(field().value).toBe("write a long letter");
});

const send = (name: string, detail: unknown) =>
  act(async () => void window.dispatchEvent(new CustomEvent(name, { detail })));

it("shows what Dex has read, and copies all of it", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await send("sheet", { type: "begins", request: "summarise this page" });
  await waitFor(() => expect(isOpen()).toBe("true"));
  expect(field().value).toBe("summarise this page");
  await send("sheet", { type: "reads", source: "cats.example", is_whole: false });
  screen.getByText("Reading cats.example…");
  await send("sheet", { type: "adds", line: "# Cats" });
  await send("sheet", { type: "adds", line: "- They sleep" });
  expect(isForEyesOnly()).toBe(false);
  await send("sheet", { type: "ends" });
  expect(isForEyesOnly()).toBe(true);
  screen.getByText("a part of it");
  expect(document.activeElement).not.toBe(field());

  // Whoever speaks to Dex sees that, and the text stays.
  await send("hearing", "what about dogs");
  expect(field().value).toBe("what about dogs");
  screen.getByText("They sleep");
  await send("hearing", null);
  expect(field().value).toBe("summarise this page");

  // It is still there for somebody who clicks on it, until they type.
  await act(async () => void window.dispatchEvent(new Event("focus")));
  screen.getByText("They sleep");
  expect(isForEyesOnly()).toBe(false);
  fireEvent.change(field(), { target: { value: "2 + 2" } });
  expect(screen.queryByText("They sleep")).toBeNull();
  screen.getByRole("option", { name: "2 + 2: 4" });
});

it("leaves alone what somebody types while something to read arrives", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  await act(async () => void render(<Composer />));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  fireEvent.change(field(), { target: { value: "and then" } });
  await send("sheet", { type: "begins", request: "summarise this page" });
  await send("sheet", { type: "adds", line: "- They sleep" });
  await send("sheet", { type: "ends" });
  expect(field().value).toBe("and then");
  expect(screen.queryByText("They sleep")).toBeNull();
  expect(isForEyesOnly()).toBe(false);
  // What they say meanwhile does not hide it either.
  await send("hearing", "what about dogs");
  expect(field().value).toBe("and then");
});

it("shows what has come meanwhile once somebody is done typing", async () => {
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  await act(async () => void render(<Composer />));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  fireEvent.change(field(), { target: { value: "and then" } });
  await send("sheet", { type: "begins", request: "listen to this meeting" });
  await send("sheet", { type: "adds", line: "- They agreed" });
  fireEvent.change(field(), { target: { value: "" } });
  expect(field().value).toBe("listen to this meeting");
  // Whoever has cleared it to type something else can go on.
  expect([field().selectionStart, field().selectionEnd]).toEqual([0, field().value.length]);
  // Also what comes only now.
  await send("sheet", { type: "adds", line: "- On Monday" });
  await send("sheet", { type: "ends" });
  expect(field().value).toBe("listen to this meeting");
  screen.getByText("They agreed");
  screen.getByText("On Monday");

  // Or they leave, and find it when they open the box again.
  fireEvent.change(field(), { target: { value: "x" } });
  await send("sheet", { type: "begins", request: "what did I miss" });
  await send("sheet", { type: "adds", line: "- The end" });
  await send("sheet", { type: "ends" });
  expect(field().value).toBe("x");
  focus.mockReturnValue(false);
  await act(async () => void window.dispatchEvent(new Event("blur")));
  focus.mockReturnValue(true);
  await act(async () => void window.dispatchEvent(new Event("focus")));
  await waitFor(() => expect(isOpen()).toBe("true"));
  expect(field().value).toBe("what did I miss");
  screen.getByText("The end");
});

it("keeps it until they have seen it, whatever they ask meanwhile", async () => {
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  await act(async () => void render(<Composer />));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  sendText.mockClear();
  sendText.mockResolvedValue();
  fireEvent.change(field(), { target: { value: "who is Anna" } });
  await send("sheet", { type: "begins", request: "listen to this meeting" });
  await send("sheet", { type: "adds", line: "- They agreed" });
  await send("sheet", { type: "ends" });
  // They send it, and the box goes away.
  fireEvent.keyDown(field(), { key: "Enter" });
  await waitFor(() => expect(sendText).toHaveBeenCalledWith("who is Anna"));
  focus.mockReturnValue(false);
  await act(async () => void window.dispatchEvent(new Event("blur")));
  await send("sheet", { type: "begins", request: "who is Anna" });
  await send("sheet", { type: "adds", line: "- A colleague" });
  screen.getByText("A colleague");
  // A click on that keeps it. Only the next time they open the box, it is something else.
  focus.mockReturnValue(true);
  await act(async () => void window.dispatchEvent(new Event("focus")));
  screen.getByText("A colleague");
  await act(async () => void window.dispatchEvent(new Event("blur")));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  await waitFor(() => expect(isOpen()).toBe("true"));
  screen.getByText("They agreed");
  // The rest of the one before does not get into it.
  await send("sheet", { type: "adds", line: "- From the office" });
  await send("sheet", { type: "ends" });
  screen.getByText("They agreed");
  for (const other of ["A colleague", "From the office"]) {
    expect(screen.queryByText(other)).toBeNull();
  }
});

it("shows it at once to somebody who has it open and types nothing", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await send("sheet", { type: "begins", request: "what did I miss" });
  await send("sheet", { type: "adds", line: "- The beginning" });
  await send("sheet", { type: "ends" });
  // They click on it to keep it, and then the meeting is over.
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  await act(async () => void window.dispatchEvent(new Event("focus")));
  await send("sheet", { type: "begins", request: "listen to this meeting" });
  await send("sheet", { type: "adds", line: "- They agreed" });
  await send("sheet", { type: "ends" });
  expect(field().value).toBe("listen to this meeting");
  screen.getByText("They agreed");
  expect(screen.queryByText("The beginning")).toBeNull();
  expect(isForEyesOnly()).toBe(false);
  answered.mockClear();
  await hear("2 + 2");
  expect(field().value).toBe("2 + 2");
  expect(isForEyesOnly()).toBe(false);
});

it("stays with whoever has clicked on it, and shows what they type", async () => {
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await send("sheet", { type: "begins", request: "how do I export a PDF?" });
  await send("sheet", { type: "reads", source: "", is_whole: true });
  screen.getByText("Writing…");
  await send("sheet", { type: "adds", line: "- Open the menu" });
  await send("hearing", "");
  expect(field().value).toBe("");

  focus.mockReturnValue(true);
  await act(async () => void window.dispatchEvent(new Event("focus")));
  expect(field().value).toBe("how do I export a PDF?");
  await send("sheet", { type: "ends" });
  expect(isForEyesOnly()).toBe(false);
  screen.getByText("Open the menu");
  // Dex has read nothing for this one, so there is nothing to say about that.
  for (const wrong of ["Writing…", "Reading…", "all of it"]) {
    expect(screen.queryByText(wrong)).toBeNull();
  }
  fireEvent.change(field(), { target: { value: "x" } });
  expect(field().value).toBe("x");
});

it("goes away again if there was nothing to read", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  await act(async () => void render(<Composer />));
  await send("sheet", { type: "begins", request: "what's on my screen" });
  await waitFor(() => expect(isOpen()).toBe("true"));
  await send("sheet", { type: "ends" });
  await waitFor(() => expect(closed).toHaveBeenCalled());
  expect(isOpen()).toBe("false");
});
