/**
 * What happens on the screen under the headline. The notch, the marks and the box in there are the
 * ones from the app, and the events here are the ones that drive them there.
 */

import type { Change } from "../../../ui/src/overlay/model";
import type { Theme } from "../theme";

export type AppName = "Mail" | "Notes" | "Calendar" | "Music" | "Settings";

/** What is on the desktop, apart from Dex. */
export type Desk = {
  /** Open windows, the one in front last. */
  open: AppName[];
  /** The reply so far. Nothing, before there is one. */
  reply: string | null;
  isSent: boolean;
  /** What is in the box, while that is open. */
  typed: string | null;
  /** Keys that the user holds. */
  keys: string | null;
};

export const EMPTY: Desk = { open: [], reply: null, isSent: false, typed: null, keys: null };

/** Something in a window, by its `data-spot`. */
type Spot = string;

export type Beat =
  | { wait: number }
  /** Something happened to Dex. */
  | { dex: Change }
  | { desk: Partial<Desk> }
  | { opens: AppName }
  /** The pointer goes there, and then perhaps clicks. */
  | { point: Spot; millis: number }
  | "press"
  /** The field that Dex types into. */
  | { field: Spot | null }
  | { mark: Spot; label: string }
  | { asks: Spot; summary: string }
  /** The user presses Enter in the box. */
  | "enter";

export type Scene = {
  id: string;
  title: string;
  text: string;
  start: Partial<Desk>;
  beats: (theme: Theme) => Beat[];
};

const wait = (ms: number): Beat => ({ wait: ms });
const dex = (change: Change): Beat => ({ dex: change });
const words = (text: string) => text.split(/(?<= )/);

/** The user says something. The words show up while they speak. */
const hear = (text: string): Beat[] => [
  dex({ type: "state", state: "idle" }),
  dex({ type: "hearing", text: "" }),
  dex({ type: "state", state: "listening" }),
  wait(620),
  ...words(text).flatMap((_, index, all) => [
    dex({
      type: "hearing",
      text: all
        .slice(0, index + 1)
        .join("")
        .trim(),
    }),
    wait(125),
  ]),
  wait(380),
  dex({ type: "caption", speaker: "user", delta: text, done: true }),
  dex({ type: "state", state: "thinking" }),
];

const say = (text: string): Beat[] => [
  dex({ type: "state", state: "speaking" }),
  ...words(text).flatMap((delta) => [
    dex({ type: "caption", speaker: "agent", delta, done: false }),
    wait(80),
  ]),
  dex({ type: "caption", speaker: "agent", delta: "", done: true }),
];

/** What Dex asks about has a number of its own, so that the answer finds it. */
export const ASKED = 2;

/** Shows what Dex does, in the words that it has for it. */
const does = (summary: string, id = 1): Beat =>
  dex({
    type: "action",
    id,
    action: { type: "clear_overlay" },
    summary,
    status: { type: "running" },
  });
const isDone = dex({ type: "state", state: "idle" });

/** Types into something on the desk, a few letters at a time. */
const types = (into: "reply" | "typed", text: string, pace: number): Beat[] =>
  Array.from(text).flatMap((_, index) => [
    {
      desk: {
        [into]: Array.from(text)
          .slice(0, index + 1)
          .join(""),
      },
    },
    wait(pace),
  ]);

const REPLY = "Running ten minutes late, sorry!";

export const SCENES: Scene[] = [
  {
    id: "works",
    title: "It does the clicking",
    text: "It reads the screen, clicks and types. If something looks hard to undo, it asks first.",
    start: { open: ["Mail"] },
    beats: () => [
      wait(700),
      ...hear("Tell Anna I’m running ten minutes late"),
      wait(650),
      does("Click “Reply”"),
      { point: "reply", millis: 700 },
      wait(780),
      "press",
      wait(180),
      { desk: { reply: "" } },
      wait(420),
      does(`Type ${REPLY.length} characters into “Reply”`),
      { field: "text" },
      wait(260),
      ...types("reply", REPLY, 36),
      wait(280),
      { field: null },
      { asks: "send", summary: "Click “Send”" },
      wait(2300),
      { desk: { keys: "⌥ Y" } },
      wait(520),
      { desk: { keys: null } },
      does("Click “Send”", ASKED),
      { point: "send", millis: 560 },
      wait(640),
      "press",
      wait(200),
      { desk: { isSent: true } },
      dex({ type: "hands", cue: { type: "rest" } }),
      wait(260),
      ...say("Sent."),
      wait(500),
      isDone,
      wait(2300),
    ],
  },
  {
    id: "opens",
    title: "It opens things",
    text: "Name as many as you like. Clear requests need no AI, so they’re instant.",
    start: {},
    beats: () => [
      wait(500),
      ...hear("Open Notes, Calendar and Music"),
      wait(260),
      does("Open Notes"),
      wait(240),
      { opens: "Notes" },
      wait(520),
      does("Open Calendar"),
      wait(240),
      { opens: "Calendar" },
      wait(520),
      does("Open Music"),
      wait(240),
      { opens: "Music" },
      wait(420),
      isDone,
      wait(3000),
    ],
  },
  {
    id: "shows",
    title: "It shows you where",
    text: "Ask how something works, and it points instead. You can click what it marks.",
    start: { open: ["Settings"] },
    beats: (theme) => {
      const other = theme === "dark" ? "Light" : "Dark";
      return [
        wait(700),
        ...hear(`Where do I turn on ${other.toLowerCase()} mode?`),
        wait(650),
        { mark: other, label: "Here" },
        ...say(`Under Appearance. Go on, click ${other}.`),
        wait(700),
        isDone,
        wait(5200),
      ];
    },
  },
  {
    id: "types",
    title: "It takes typing, too",
    text: "⌥D opens a box for apps, sums, units, time zones, and what you’d rather not say.",
    start: {},
    beats: () => [
      wait(700),
      { desk: { keys: "⌥ D" } },
      wait(300),
      { desk: { typed: "" } },
      wait(420),
      { desk: { keys: null } },
      wait(500),
      ...types("typed", "15% of 240", 62),
      wait(1100),
      "enter",
      wait(1200),
      { desk: { typed: "" } },
      wait(260),
      ...types("typed", "3pm London in Tokyo", 44),
      wait(1900),
      { desk: { typed: "" } },
      wait(260),
      ...types("typed", "open mu", 70),
      wait(800),
      { desk: { typed: null } },
      wait(320),
      does("Open Music"),
      dex({ type: "state", state: "thinking" }),
      wait(260),
      { opens: "Music" },
      wait(500),
      isDone,
      wait(2400),
    ],
  },
];

/** How long a scene takes. */
export const lengthOf = (beats: Beat[]) =>
  beats.reduce(
    (sum, beat) => sum + (typeof beat === "object" && "wait" in beat ? beat.wait : 0),
    0,
  );
