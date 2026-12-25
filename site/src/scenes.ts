/** What people can say, and what the notch does then. The same events drive it in the app. */

import type { Change } from "../../ui/src/overlay/model";

export type Step = [wait: number, change: Change];
export type Scene = { say: string; note: string; steps: Step[] };

const hear = (text: string): Step[] => {
  const words = text.split(" ");
  return [
    [0, { type: "state", state: "idle" }],
    [0, { type: "hearing", text: "" }],
    [0, { type: "state", state: "listening" }],
    ...words.map((_, index): Step => {
      const said = words.slice(0, index + 1).join(" ");
      return [index === 0 ? 520 : 120, { type: "hearing", text: said }];
    }),
    [420, { type: "caption", speaker: "user", delta: text, done: true }],
    [0, { type: "state", state: "thinking" }],
  ];
};

let id = 100;
/** Does something, in the words that the notch uses for it. */
const act = (summary: string, wait: number): Step[] => {
  id += 1;
  const action = { type: "clear_overlay" } as const;
  return [[wait, { type: "action", id, action, summary, status: { type: "running" } }]];
};

const answer = (text: string): Step[] => [
  [380, { type: "state", state: "speaking" }],
  ...text
    .split(/(?<= )/)
    .map((delta): Step => [85, { type: "caption", speaker: "agent", delta, done: false }]),
  [0, { type: "caption", speaker: "agent", delta: "", done: true }],
];
const done: Step[] = [[900, { type: "state", state: "idle" }]];

/** Nothing to say. */
export const REST: Step[] = [
  [0, { type: "state", state: "idle" }],
  [0, { type: "quiet" }],
];

export const SCENES: Scene[] = [
  {
    say: "Open Safari, Notes and Spotify",
    note: "All three, one after the other. Clear requests like this one never reach an AI model.",
    steps: [
      ...hear("Open Safari, Notes and Spotify"),
      ...act("Open Safari", 250),
      ...act("Open Notes", 750),
      ...act("Open Spotify", 750),
      ...done,
    ],
  },
  {
    say: "Search YouTube for lofi beats",
    note: "Straight to the results. This one needs no AI model either.",
    steps: [...hear("Search YouTube for lofi beats"), ...act("Open youtube.com", 300), ...done],
  },
  {
    say: "Where do I turn on dark mode?",
    note: "Ask where or how, and Dex points at it instead of doing it for you.",
    steps: [
      ...hear("Where do I turn on dark mode?"),
      ...answer("In System Settings, under Appearance. I’ve marked it for you."),
      ...done,
    ],
  },
  {
    say: "What is 47 times 19?",
    note: "Worked out on your Mac.",
    steps: [...hear("What is 47 times 19?"), ...answer("That is 893."), ...done],
  },
  {
    say: "Clean up my downloads",
    note: "Dex stops and asks before anything that is hard to undo.",
    steps: [
      ...hear("Clean up my downloads"),
      ...act("Open Finder", 500),
      [
        1100,
        {
          type: "action",
          id: 99,
          action: {
            type: "click",
            at: { x: 0.5, y: 0.5 },
            button: "left",
            double: false,
            name: null,
            into: false,
          },
          summary: "Click “Move to Trash”",
          status: { type: "awaiting_approval", reason: "risky_target" },
        },
      ],
    ],
  },
];

/** Small talk, for the large notch. */
export const KIND: { say: string; steps: Step[] }[] = [
  {
    say: "Hey Dex",
    steps: [
      [0, { type: "state", state: "idle" }],
      [0, { type: "hearing", text: "" }],
      [0, { type: "state", state: "listening" }],
      [2600, { type: "state", state: "idle" }],
    ],
  },
  { say: "Thanks", steps: [[0, { type: "feeling", feeling: "thanked" }]] },
  { say: "Cool", steps: [[0, { type: "feeling", feeling: "praised" }]] },
  { say: "Love you", steps: [[0, { type: "feeling", feeling: "loved" }]] },
];
