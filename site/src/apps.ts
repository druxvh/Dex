import type { App } from "../../ui/src/lib/ipc";

/** A page cannot know which applications there are. These come with every Mac. */
const NAMES = [
  "Safari",
  "Music",
  "Mail",
  "Maps",
  "Messages",
  "Notes",
  "Calendar",
  "Calculator",
  "Finder",
  "FaceTime",
  "Photos",
  "Podcasts",
  "Preview",
  "Reminders",
  "Settings",
  "Terminal",
  "Weather",
];

/** Those whose names a text begins, as the app would find them. */
export function appsLike(text: string): App[] {
  const typed = text.trim().toLowerCase();
  const found = NAMES.filter((name) => name.toLowerCase().startsWith(typed));
  return found.slice(0, 4).map((name) => ({ name, icon: null }));
}
