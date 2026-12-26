import { beforeEach, expect, it, vi } from "vitest";

const root = document.documentElement;

/** Loads the page's memory of the theme afresh, as a new visit does. */
async function visit() {
  vi.resetModules();
  return import("./theme");
}

beforeEach(() => {
  localStorage.clear();
  root.dataset.theme = "light";
  vi.stubGlobal("matchMedia", () => ({ matches: true })); // less motion, so nothing waits
});

it("switches the page and remembers it", async () => {
  const { switchTheme } = await visit();
  switchTheme({ x: 0, y: 0 });
  expect(root.dataset.theme).toBe("dark");
  expect(localStorage.getItem("dex-theme")).toBe("dark");
  switchTheme({ x: 0, y: 0 });
  expect(root.dataset.theme).toBe("light");
  expect(localStorage.getItem("dex-theme")).toBe("light");
});

it("does nothing if that theme is on already", async () => {
  const { switchTheme } = await visit();
  switchTheme({ x: 0, y: 0 }, "light");
  expect(localStorage.getItem("dex-theme")).toBeNull();
});

it("works without anywhere to remember it", async () => {
  const { switchTheme } = await visit();
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("not allowed");
  });
  switchTheme({ x: 0, y: 0 }, "dark");
  expect(root.dataset.theme).toBe("dark");
});
