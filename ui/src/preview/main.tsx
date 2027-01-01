/**
 * Shows the windows in a normal browser: the overlay with a button for every state, and
 * `#signin`, `#settings`, `#welcome` and `#composer`, and every mood of its face in `#faces`.
 * Development only: not part of the build.
 */
import "../style.css";
import "../settings/settings.css";
import type { Channel } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { type ReactNode, useEffect } from "react";
import type { Event } from "../bindings/Event";
import type { Feeling } from "../bindings/Feeling";
import { Composer } from "../composer/Composer";
import type { Language, SettingsView } from "../lib/ipc";
import { PLAIN_LOOK } from "../lib/look";
import { mount } from "../lib/mount";
import { Overlay } from "../overlay/Overlay";
import { Settings } from "../settings/Settings";
import { Faces } from "./Faces";

const page = location.hash.slice(1);

const settings: SettingsView = {
  settings: {
    model: { provider: "anthropic", model: "", base_url: null, pace: "quick" },
    transcriber: { language: "en" },
    listening: "by_name",
    voice: { type: "system" },
    control: "guarded",
    commands: false,
    pointer: "normal",
    connection: { type: "local" },
    appearance: PLAIN_LOOK.appearance,
    history: "month",
    welcomed: !location.hash.startsWith("#welcome"),
  },
  screen_allowed: true,
  control_allowed: false,
  sound_allowed: false,
  active: false,
};

const history = [
  { id: 4, kind: "ended", summary: "", detail: "", asked: false },
  { id: 3, kind: "denied", summary: "Click “Delete”", detail: "You said no", asked: true },
  { id: 2, kind: "done", summary: "Type 12 characters into “Search”", detail: "", asked: false },
  { id: 1, kind: "started", summary: "", detail: "", asked: false },
].map((entry) => ({ ...entry, at: Date.now() - (5 - entry.id) * 60_000 }));

const LANGUAGES: Language[] = [
  { code: "en", name: "English", own_name: "English", knows_name: true, missing: null },
  { code: "hi", name: "Hindi", own_name: "हिन्दी", knows_name: true, missing: 31_845_582 },
  { code: "ja", name: "Japanese", own_name: "日本語", knows_name: false, missing: 38_764_152 },
];

mockWindows("overlay");
mockIPC(
  (command, args) => {
    if (command === "overlay_ready") return { active: true, inset: 0, look: PLAIN_LOOK };
    if (command === "composer_ready") return { active: true, inset: 0, look: PLAIN_LOOK };
    if (command === "find_apps") {
      const { text } = args as { text: string };
      const names = ["Safari", "Notes", "Music", "Mail", "Calendar", "System Settings"];
      const found = names.filter((name) => name.toLowerCase().startsWith(text.toLowerCase()));
      return found.map((name) => ({ name, icon: null }));
    }
    // `dispatchEvent(new CustomEvent("lookup", { detail: { id: 1, text: "2 + 2" } }))` is what
    // happens in the box when somebody asks that aloud.
    if (command === "load_rates") return null;
    if (command === "load_history") return history;
    if (command === "load_settings") return settings;
    if (command === "has_key") return true;
    // `#signin-ways` is what a build with accounts shows.
    if (command === "load_account") return { available: page !== "signin", profile: null };
    if (command === "sign_in_ways") {
      return { google: true, github: true, apple: false, email: true };
    }
    if (command === "sign_in") {
      return wait(2_000).then(() => ({ name: "Ada Lovelace", email: "ada@example.com" }));
    }
    if (command === "list_models") return ["model-a", "model-b"];
    if (command === "list_languages") return LANGUAGES;
    if (command === "fetch_language") return arrive(args as Parameters<typeof arrive>[0]);
  },
  { shouldMockEvents: true },
);

/** A language that takes five seconds to arrive. */
async function arrive({ code, progress }: { code: string; progress: Channel<number> }) {
  for (let share = 0; share <= 100; share += 2) {
    await wait(100);
    progress.onmessage(share);
  }
  for (const language of LANGUAGES) if (language.code === code) language.missing = null;
}

const send = (event: Event) => void emit("dex", event);
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const speak = async (text: string) => {
  send({ type: "state", state: "speaking" });
  for (const word of text.split(/(?<= )/)) {
    send({ type: "caption", speaker: "agent", delta: word, done: false });
    await wait(95);
  }
  send({ type: "caption", speaker: "agent", delta: "", done: true });
};
const hear = (text: string) => send({ type: "caption", speaker: "user", delta: text, done: true });

const LONG_REQUEST = "open Safari and play some music";

const FEELINGS: Record<string, Feeling> = {
  thanks: "thanked",
  cool: "praised",
  "love you": "loved",
  hello: "greeted",
  cute: "flattered",
  "good boy": "petted",
  haha: "amused",
  yay: "cheered",
  "bad dex": "scolded",
  "good night": "dismissed",
  boo: "spooked",
  dance: "danced",
};

const scenes: Record<string, () => void | Promise<void>> = {
  idle: () => {
    send({ type: "session", active: true });
    send({ type: "state", state: "idle" });
  },
  listening: async () => {
    send({ type: "state", state: "listening" });
    for (const text of ["", "open", "open Safari", "open Safari and play", LONG_REQUEST]) {
      send({ type: "hearing", text });
      await wait(420);
    }
    hear(LONG_REQUEST);
    send({ type: "state", state: "thinking" });
  },
  queue: () => {
    hear("Open Safari");
    send({ type: "state", state: "thinking" });
    send({ type: "queue", tasks: ["play some music on YouTube", "open Mail"] });
  },
  "follow up": () => {
    send({ type: "state", state: "idle" });
    send({ type: "follow_up", open: true });
  },
  scrolling: () => {
    send({ type: "state", state: "idle" });
    send({ type: "scrolls", motion: { type: "page", speed: 30 } });
  },
  "scrolling back, fast": () => send({ type: "scrolls", motion: { type: "page", speed: -120 } }),
  reels: () => {
    send({ type: "scrolls", motion: null });
    send({ type: "scrolls", motion: { type: "feed" } });
  },
  "no scrolling": () => send({ type: "scrolls", motion: null }),
  "hears a video": () => send({ type: "sound", on: true }),
  "hears nothing": () => send({ type: "sound", on: false }),
  "hey dex": async () => {
    send({ type: "state", state: "idle" });
    send({ type: "hearing", text: "" });
    send({ type: "state", state: "listening" });
  },
  ...Object.fromEntries(
    Object.entries(FEELINGS).map(([say, feeling]) => [
      say,
      () => send({ type: "feeling", feeling }),
    ]),
  ),
  thinking: () => {
    hear("How do I turn on dark mode?");
    send({ type: "state", state: "thinking" });
  },
  speaking: async () => {
    hear("How do I turn on dark mode?");
    await speak(
      "Open System Settings and choose Appearance. I've marked it for you. " +
        "Pick Dark, and every window follows right away. If you'd rather have it switch " +
        "with the time of day, choose Auto instead.",
    );
    send({ type: "state", state: "idle" });
  },
  pointing: () =>
    send({
      type: "action",
      id: 1,
      action: {
        type: "annotate",
        area: { x: 0.12, y: 0.38, width: 0.2, height: 0.09 },
        label: "Appearance",
      },
      summary: "Highlight “Appearance”",
      status: { type: "done" },
    }),
  asking: () =>
    send({
      type: "action",
      id: 2,
      action: {
        type: "click",
        at: { x: 0.7, y: 0.6 },
        button: "left",
        double: false,
        name: null,
        into: false,
      },
      summary: "Click “Move to Trash”",
      status: { type: "awaiting_approval", reason: "risky_target" },
    }),
  working: async () => {
    hear("Search for the invoice from March");
    send({ type: "state", state: "thinking" });
    const act = (summary: string) =>
      send({
        type: "action",
        id: 9,
        action: { type: "clear_overlay" },
        summary,
        status: { type: "running" },
      });
    const glide = async (from: [number, number], to: [number, number]) => {
      const point = ([x, y]: [number, number]) => ({ x, y });
      send({
        type: "hands",
        cue: { type: "glide", from: point(from), to: point(to), millis: 320 },
      });
      await wait(360);
      send({ type: "hands", cue: { type: "press" } });
      send({ type: "hands", cue: { type: "rest" } });
      await wait(900);
    };
    act("Click “Search”");
    await glide([0.8, 0.8], [0.3, 0.3]);
    act("Type 13 characters into “Search”");
    const area = { x: 0.2, y: 0.27, width: 0.24, height: 0.06 };
    send({ type: "hands", cue: { type: "typing", area } });
    await wait(1200);
    send({ type: "hands", cue: { type: "rest" } });
    act("Click “invoice-march.pdf”");
    await glide([0.3, 0.3], [0.62, 0.55]);
    send({ type: "state", state: "idle" });
  },
  typing: () =>
    send({
      type: "action",
      id: 3,
      action: { type: "type", text: "git push --force origin main\n" },
      summary: "Type 29 characters into “Terminal”",
      status: { type: "awaiting_approval", reason: "submits_text" },
    }),
  website: () =>
    send({
      type: "action",
      id: 4,
      action: { type: "open_website", address: "https://www.google.com/search?q=lofi%20beats" },
      summary: "Open google.com",
      status: { type: "awaiting_approval", reason: "opens_website" },
    }),
  command: () =>
    send({
      type: "action",
      id: 5,
      action: {
        type: "run_command",
        command: {
          program: "mkdir",
          arguments: ["-p", "~/Desktop/My Trip"],
          folder: "~",
          line: "mkdir -p ~/'Desktop/My Trip'",
        },
      },
      summary: "Run “mkdir”",
      status: { type: "awaiting_approval", reason: "runs_command" },
    }),
  problem: () =>
    send({ type: "problem", message: "OpenAI rejected the API key. Check it in Settings" }),
  stop: () => send({ type: "killed" }),
  end: () => send({ type: "session", active: false }),
};

/** Passes the pointer on, as the app does. */
function usePointer() {
  useEffect(() => {
    let wasNear = false;
    const pass = ({ clientX: x, clientY: y }: PointerEvent) => {
      const notch = document.querySelector(".notch")?.getBoundingClientRect();
      const isNear = !!notch && x > notch.left && x < notch.right && y < notch.bottom;
      if (isNear !== wasNear) void emit("hover", isNear);
      wasNear = isNear;
      void emit("pointer", { x: x / window.innerWidth, y: y / window.innerHeight });
    };
    window.addEventListener("pointermove", pass);
    return () => window.removeEventListener("pointermove", pass);
  }, []);
}

function Stage() {
  usePointer();
  return (
    <>
      <div className="fixed inset-0 bg-[linear-gradient(160deg,#5b7fb8,#c58ca4_55%,#e8c9a0)]">
        <div className="absolute inset-x-0 top-0 h-7 bg-white/25" />
        <div className="absolute top-[14%] left-[8%] h-[70%] w-[84%] rounded-xl bg-white/85 shadow-2xl" />
      </div>
      <Overlay />
      <nav className="fixed inset-x-0 bottom-3 flex flex-wrap justify-center gap-1.5">
        {Object.entries(scenes).map(([name, play]) => (
          <button
            key={name}
            type="button"
            className="rounded-lg bg-black/70 px-3 py-1.5 text-xs text-white"
            onClick={() => void play()}
          >
            {name}
          </button>
        ))}
      </nav>
    </>
  );
}

const isSettings = ["settings", "welcome", "signin", "signin-ways"].includes(page);
if (page.startsWith("signin")) localStorage.clear();
else localStorage.setItem("sign-in-skipped", "yes");
document.body.className = isSettings ? "settings" : page || "overlay";
const pages: Record<string, ReactNode> = { composer: <Composer />, faces: <Faces /> };
mount(isSettings ? <Settings /> : (pages[page] ?? <Stage />));
