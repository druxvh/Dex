import type { IconName } from "../lib/Icon";
import type { App } from "../lib/ipc";
import type { Answer } from "./answers";

/** Something that can be done with a line in the list. */
export type Action = { id: string; label: string; icon: IconName; keys?: string } & (
  | { type: "copy" | "ask" | "fill"; text: string }
  /** Leaves it to chance once more. */
  | { type: "again" }
);

/** A line in the list. The first action is what Enter does. */
export type Result = {
  id: string;
  title: string;
  /** What kind of thing it is, on the right. */
  hint: string;
  icon: IconName;
  /** A picture instead of the icon, as a `data:` address. */
  picture?: string;
  answer?: Answer;
  actions: [Action, ...Action[]];
};

/** What people can try, for whoever does not know what to type. */
const EXAMPLES: [text: string, hint: string, icon: IconName][] = [
  ["15% of 240", "Sums", "sum"],
  ["$100 in euros", "Currencies", "money"],
  ["10 km in miles", "Units", "unit"],
  ["3pm London in Tokyo", "Times", "time"],
  ["days until new year", "Dates", "date"],
  ["open Safari", "Applications", "app"],
];

const OPENING = /^(?:open|launch|start|switch to|go to)\s+(.+)$/i;
const QUITTING = /^(?:quit|close|exit)\s+(.+)$/i;
/** Longer texts are sentences and no names. */
const LONGEST_NAME = 40;

/** The application that a text may be about, and whether it should open or quit. */
export type Wanted = { name: string; quits: boolean; isClear: boolean };

/** Finds the name in "open saf", "quit mail" and "saf". */
export function wantedApp(text: string): Wanted | null {
  const said = text.trim();
  const [opening, quitting] = [OPENING.exec(said)?.[1], QUITTING.exec(said)?.[1]];
  const name = opening ?? quitting ?? said;
  if (name === "" || name.length > LONGEST_NAME) return null;
  return { name, quits: quitting !== undefined, isClear: name !== said };
}

/** Lists what can be done with what somebody has typed so far, the most likely first. */
export function suggest(text: string, answer: Answer | null, apps: App[]): Result[] {
  const said = text.trim();
  if (said === "") return EXAMPLES.map(example);
  const ask: Result = {
    id: "ask",
    title: said,
    hint: "Ask Dex",
    icon: "ask",
    actions: [{ id: "ask", type: "ask", label: "Ask Dex", icon: "ask", text: said }],
  };
  if (answer) return [worked(answer, said), ask];
  const wanted = wantedApp(said);
  return wanted ? [...apps.map((app) => launch(app, wanted)), ask] : [ask];
}

const example = ([text, hint, icon]: (typeof EXAMPLES)[number]): Result => ({
  id: `example-${icon}`,
  title: text,
  hint,
  icon,
  actions: [{ id: "fill", type: "fill", label: "Try it", icon: "arrow", text }],
});

function worked(answer: Answer, said: string): Result {
  const details = answer.details ?? [];
  return {
    id: "answer",
    title: answer.value,
    hint: "",
    icon: answer.kind,
    answer,
    actions: [
      { id: "copy", type: "copy", label: "Copy", icon: "copy", text: answer.copy },
      ...(answer.again
        ? [{ id: "again", type: "again", label: "Try again", icon: "again", keys: "⌘R" } as const]
        : []),
      ...details.map(
        ({ label, value }) =>
          ({
            id: `copy-${label}`,
            type: "copy",
            label: `Copy ${label}`,
            icon: "copy",
            text: value,
          }) as const,
      ),
      { id: "ask", type: "ask", label: "Ask Dex instead", icon: "ask", keys: "⌘↵", text: said },
    ],
  };
}

/** The words that Dex understands without a model: see `dex_core::instant`. */
function launch({ name, icon }: App, { quits }: Wanted): Result {
  const open: Action = {
    id: "open",
    type: "ask",
    label: `Open ${name}`,
    icon: "arrow",
    text: `open ${name}`,
  };
  const quit: Action = {
    id: "quit",
    type: "ask",
    label: `Quit ${name}`,
    icon: "leave",
    text: `quit ${name}`,
  };
  return {
    id: `app-${name}`,
    title: name,
    hint: quits ? "Quit" : "Open",
    icon: "app",
    ...(icon ? { picture: icon } : {}),
    actions: quits ? [quit, open] : [open, quit],
  };
}
