import { useSyncExternalStore } from "react";

export type Theme = "light" | "dark";
type Spot = { x: number; y: number };

/** The script in index.html reads it as well, before anything is drawn. */
const KEY = "dex-theme";
/** How long the night takes from the button to the words of the hero. */
const TO_WORDS_MS = 430;

const root = document.documentElement;
let state: { theme: Theme; from: Spot | null } = {
  theme: root.dataset.theme === "dark" ? "dark" : "light",
  from: null,
};
const listeners = new Set<() => void>();

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

/** The theme, and where on the screen the visitor has switched to it. */
export const useTheme = () => useSyncExternalStore(subscribe, () => state);

const show = () => {
  root.dataset.theme = state.theme;
};

/** Switches between light and dark. It starts light, whatever the system prefers. */
export function switchTheme(from: Spot, theme: Theme = state.theme === "dark" ? "light" : "dark") {
  if (theme === state.theme) return;
  state = { theme, from };
  try {
    localStorage.setItem(KEY, theme);
  } catch {
    // Then it only lasts for this visit.
  }
  for (const listener of listeners) listener();
  const isStill = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (isStill) show();
  // The valley turns by itself, dot by dot, and the words when it gets to them.
  else if (window.scrollY < window.innerHeight * 0.6) setTimeout(show, TO_WORDS_MS);
  else if (document.startViewTransition) document.startViewTransition(show);
  else show();
}

/** The middle of what was clicked. */
export function middleOf(element: Element): Spot {
  const { x, y, width, height } = element.getBoundingClientRect();
  return { x: x + width / 2, y: y + height / 2 };
}
