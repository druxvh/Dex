import type { ActionRecord } from "../bindings/ActionRecord";
import type { Reason } from "../bindings/Reason";

const WHY: Record<Reason, string> = {
  guide_only: "Dex is in guide mode",
  always_ask: "You asked to confirm every action",
  password_field: "This is a password field",
  own_window: "This would change Dex itself",
  risky_target: "This may be hard to undo",
  unknown_target: "Dex can’t tell what this would change",
  double_click: "A double-click can open or start something",
  no_text_field: "This is not a text field, so letters may act as shortcuts",
  submits_text: "This text can submit a form or run a command",
  long_text: "This is a lot of text",
  unlisted_hotkey: "This shortcut can change or close things",
  opens_website: "This tells the website everything in the address",
  commands_off: "Commands are off",
  runs_command: "This command can change something",
  after_output: "Dex has read what a command printed, which may have misled it",
  ruinous_command: "This command can ruin the computer",
  unsaid_command: "This would run in a terminal",
  system_question: "macOS asks you this",
};

/** Asks the user to approve one action, showing exactly what would happen. */
export function Question({ record }: { record: ActionRecord }) {
  const { action, status, summary } = record;
  return (
    <div className="question" role="alert">
      <p className="question-what">{describe(record) ?? summary}?</p>
      {action.type === "type" && <pre className="typed">{visible(action.text)}</pre>}
      {action.type === "open_website" && <pre className="typed">{visible(action.address)}</pre>}
      {action.type === "play_video" && <pre className="typed">{visible(action.search)}</pre>}
      {action.type === "run_command" && (
        <>
          <pre className="typed">{visible(action.command.line)}</pre>
          {action.command.folder !== "~" && (
            <p className="question-where">in {visible(action.command.folder)}</p>
          )}
        </>
      )}
      {status.type === "awaiting_approval" && <p className="question-why">{WHY[status.reason]}</p>}
      <p className="question-keys">
        <span>
          <kbd>⌥ Y</kbd> Allow
        </span>
        <span>
          <kbd>⌥ N</kbd> Don’t allow
        </span>
      </p>
    </div>
  );
}

const SYMBOLS: Record<string, string> = { primary: "⌘", control: "⌃", alt: "⌥", shift: "⇧" };

function describe({ action }: ActionRecord): string | null {
  if (action.type !== "hotkey") return null;
  const key = typeof action.key === "string" ? action.key : String(action.key);
  const held = action.modifiers.map((modifier) => SYMBOLS[modifier] ?? modifier).join(" ");
  return `Press ${held} ${key.length === 1 ? key.toUpperCase() : key}`.replace(/\s+/g, " ");
}

const HEAD = 220;
const TAIL = 120;
/** With more line breaks than this, they are only marked, so the text cannot grow endlessly. */
const MAX_BREAKS = 5;

/**
 * Prepares text for approval: whatever is in it can be seen. Line breaks and invisible
 * characters are marked, because they can run a command or disguise one. Long text keeps its
 * end, where something unexpected would be easy to miss.
 */
export function visible(text: string): string {
  const symbols = Array.from(text.replace(/\r\n?/g, "\n"), symbol);
  let shown = symbols;
  if (length(symbols) > HEAD + TAIL) {
    const head = fitting(symbols, HEAD);
    const tail = fitting(symbols.toReversed(), TAIL).toReversed();
    const hidden = symbols.length - head.length - tail.length;
    shown = [...head, `\n… ${hidden} more characters …\n`, ...tail];
  }
  const breaks = shown.filter((part) => part === BREAK).length;
  return shown.map((part) => (part === BREAK && breaks > MAX_BREAKS ? "⏎ " : part)).join("");
}

const BREAK = "⏎\n";

function symbol(character: string): string {
  if (character === "\n") return BREAK;
  if (character === "\t") return "⇥";
  if (!/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(character)) return character;
  return `⟨${(character.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, "0")}⟩`;
}

const length = (parts: string[]) => parts.reduce((sum, part) => sum + part.length, 0);

/** The first parts that fit into `limit` characters together. */
function fitting(parts: string[], limit: number): string[] {
  let room = limit;
  const end = parts.findIndex((part) => {
    room -= part.length;
    return room < 0;
  });
  return end < 0 ? parts : parts.slice(0, end);
}
