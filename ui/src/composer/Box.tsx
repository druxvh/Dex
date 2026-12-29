import { AnimatePresence, LayoutGroup, motion } from "motion/react";
import { type Ref, useEffect, useId, useRef } from "react";
import { Icon } from "../lib/Icon";
import { type Look, SCALE } from "../lib/look";
import { Eyes } from "../overlay/Eyes";
import type { Mood } from "../overlay/mood";
import { Ears, GROW } from "../overlay/Notch";
import { AnswerCard } from "./AnswerCard";
import { SheetView } from "./SheetView";
import type { Page } from "./sheet";
import type { Action, Result } from "./suggest";
import type { Box as State } from "./useBox";

const RADIUS = 18;
const EAR = 12;
/** What it folds up into: the notch at rest, or nothing if that is not there. */
const NOTCH = { width: 62, height: 28 };
const GLIDE = { type: "spring", stiffness: 700, damping: 46 } as const;
/** Letters that the eyes follow before they are at the corner. */
const FAR = 34;

type Props = {
  box: State;
  look: Look;
  open: boolean;
  /** Whether it hangs from the edge of a screen, or stands on its own in a page. */
  hangs?: boolean;
  /** Whether there is a notch to grow out of. */
  fromNotch?: boolean;
  /** Height of the camera housing that it goes around. */
  inset?: number;
  panel?: Ref<HTMLDivElement>;
  field?: Ref<HTMLInputElement>;
  onFocus?: () => void;
  /**
   * How many milliseconds it stays, if it only shows an answer, and what happens then. There is
   * nothing about keys in it meanwhile, because the keyboard is somewhere else.
   */
  stays?: { ms: number; onEnd: () => void } | null;
  /** What somebody is saying to Dex. It shows where they would type. */
  heard?: string | null;
  /** What Dex has read, instead of suggestions, and how to copy that. */
  sheet?: { page: Page; copy: (text: string) => Promise<void> } | null;
};

/** The box: a field, and what can be done with what is typed into it. */
export function Box(props: Props) {
  const { box, look, open, hangs = true, fromNotch = true, inset = 0, panel, field } = props;
  const { stays = null, sheet = null, heard = null } = props;
  const { text, picked, problem, copied, menu, result } = box;
  const results = stays === null ? box.results : box.results.filter(({ answer }) => answer);
  const id = useId();
  const { appearance } = look;
  const { background } = appearance;
  const scale = SCALE[appearance.size];
  const folded = {
    width: NOTCH.width * scale,
    height: fromNotch ? NOTCH.height * scale + inset : 0,
  };
  const radius = open ? RADIUS : 11 * scale;
  const corners = hangs
    ? { borderBottomLeftRadius: radius, borderBottomRightRadius: radius }
    : { borderRadius: 14 };
  const mood: Mood =
    heard !== null
      ? "listening"
      : problem
        ? "worried"
        : copied
          ? "happy"
          : sheet && !sheet.page.isDone
            ? "thinking"
            : stays !== null && open
              ? "speaking"
              : "idle";
  // They follow the text, and then the line that is picked.
  const toward =
    text === "" ? null : { x: Math.min(1, 0.3 + text.length / FAR), y: Math.min(1, picked / 3) };
  return (
    <LayoutGroup id={id}>
      <motion.div
        ref={panel}
        layout
        initial={false}
        transition={GROW}
        className="box"
        data-open={open}
        data-hangs={hangs}
        data-hears={heard !== null}
        style={{ ...corners, ...(open ? {} : folded) }}
      >
        {hangs && (open || fromNotch) && (
          <Ears size={open ? EAR : 9 * scale} background={background} />
        )}
        <span className="glass" data-background={background} data-preview={!hangs} />
        <div className="box-clip">
          <motion.div
            layout="position"
            transition={GROW}
            className="box-inside"
            style={{ paddingTop: inset }}
            animate={{ opacity: open ? 1 : 0 }}
          >
            <div className="box-field">
              <Eyes mood={mood} shape={appearance.eyes} toward={toward} />
              <input
                ref={field}
                value={heard ?? text}
                onChange={(event) => box.setText(event.target.value)}
                onKeyDown={box.onKeyDown}
                onFocus={props.onFocus}
                role="combobox"
                aria-label="Ask Dex"
                aria-expanded="true"
                aria-controls={`${id}-list`}
                aria-activedescendant={`${id}-${result.id}`}
                aria-autocomplete="list"
                placeholder="Ask, open or work something out"
                autoComplete="off"
                autoCorrect="off"
                autoCapitalize="off"
                spellCheck={false}
              />
            </div>
            {problem && (
              <p role="alert" className="box-problem">
                {problem}
              </p>
            )}
            {sheet ? (
              <SheetView {...sheet} />
            ) : (
              <div id={`${id}-list`} role="listbox" aria-label="Suggestions" className="box-list">
                {results.map((entry, index) => {
                  const common = {
                    id: `${id}-${entry.id}`,
                    result: entry,
                    isPicked: index === picked,
                    onPick: () => index !== picked && box.pick(index),
                    onRun: box.perform,
                  };
                  return entry.answer ? (
                    <AnswerCard key={entry.id} {...common} answer={entry.answer} copied={copied} />
                  ) : (
                    <Line key={entry.id} {...common} order={index} />
                  );
                })}
              </div>
            )}
            {stays ? <Rest key={text} {...stays} /> : !sheet && <Footer box={box} />}
            {/* Says the answer to those who cannot see it. */}
            <p role="status" className="sr-only">
              {result.answer && `${result.answer.asked}: ${result.answer.value}`}
              {copied && ". Copied"}
            </p>
          </motion.div>
        </div>
        <AnimatePresence>
          {open && menu !== null && (
            <Menu key="menu" result={result} at={menu} onPick={box.setMenu} onRun={box.perform} />
          )}
        </AnimatePresence>
      </motion.div>
    </LayoutGroup>
  );
}

export type LineProps = {
  id: string;
  result: Result;
  isPicked: boolean;
  onPick: () => void;
  onRun: (action: Action) => void;
};

/** What the picked line has behind it. There is one, which glides from line to line. */
export const Picked = () => (
  <motion.span layoutId="picked" transition={GLIDE} className="box-picked" />
);

function Line({ id, result, isPicked, onPick, onRun, order }: LineProps & { order: number }) {
  return (
    // The keyboard is with the field, which says what is picked.
    <motion.div
      id={id}
      role="option"
      aria-selected={isPicked}
      className="box-line"
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, delay: order * 0.025, ease: "easeOut" }}
      onPointerMove={onPick}
      onPointerDown={(event) => event.preventDefault()}
      onClick={() => onRun(result.actions[0])}
    >
      {isPicked && <Picked />}
      <span className="box-tile" data-kind={result.icon}>
        {result.picture ? <img src={result.picture} alt="" /> : <Icon name={result.icon} />}
      </span>
      <span className="box-title">{result.title}</span>
      <span className="box-hint">{result.hint}</span>
    </motion.div>
  );
}

/** How long an answer still stays. It waits for whoever has the pointer on it. */
function Rest({ ms, onEnd }: { ms: number; onEnd: () => void }) {
  return (
    <span
      className="box-rest"
      style={{ animationDuration: `${ms}ms` }}
      onAnimationEnd={onEnd}
      aria-hidden="true"
    />
  );
}

/** What Enter does right now, and the other keys that do something. */
function Footer({ box }: { box: State }) {
  const { result, menu, setMenu, text } = box;
  const action = result.actions[menu ?? 0] ?? result.actions[0];
  return (
    <div className="box-foot">
      <kbd>↵</kbd>
      <span className="box-does">
        <AnimatePresence mode="popLayout" initial={false}>
          <motion.span
            key={action.label}
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={{ duration: 0.14 }}
          >
            {action.label}
          </motion.span>
        </AnimatePresence>
      </span>
      {result.actions.length > 1 && (
        <button
          type="button"
          tabIndex={-1}
          aria-expanded={menu !== null}
          onPointerDown={(event) => event.preventDefault()}
          onClick={() => setMenu(menu === null ? 0 : null)}
        >
          More <kbd>⌘K</kbd>
        </button>
      )}
      {box.canGoBack && (
        <button
          type="button"
          tabIndex={-1}
          onPointerDown={(event) => event.preventDefault()}
          onClick={box.back}
        >
          {menu !== null ? "Back" : text === "" ? "Close" : "Clear"} <kbd>esc</kbd>
        </button>
      )}
    </div>
  );
}

type MenuProps = {
  result: Result;
  at: number;
  onPick: (index: number) => void;
  onRun: (action: Action) => void;
};

/** Everything else that can be done with the picked line. */
function Menu({ result, at, onPick, onRun }: MenuProps) {
  const chosen = useRef<HTMLDivElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: another line is chosen
  useEffect(() => {
    chosen.current?.scrollIntoView?.({ block: "nearest" });
  }, [at]);
  return (
    <motion.div
      role="menu"
      aria-label={`More for ${result.title}`}
      className="box-menu"
      initial={{ opacity: 0, scale: 0.94, y: 8 }}
      animate={{ opacity: 1, scale: 1, y: 0 }}
      exit={{ opacity: 0, scale: 0.97, y: 4, transition: { duration: 0.1 } }}
      transition={{ type: "spring", stiffness: 560, damping: 36 }}
    >
      {result.actions.map((action, index) => (
        // biome-ignore lint/a11y/useFocusableInteractive: the keyboard is with the field
        // biome-ignore lint/a11y/useKeyWithClickEvents: the keyboard is with the field
        <div
          key={action.id}
          ref={index === at ? chosen : null}
          role="menuitem"
          aria-current={index === at}
          className="box-choice"
          onPointerMove={() => index !== at && onPick(index)}
          onPointerDown={(event) => event.preventDefault()}
          onClick={() => onRun(action)}
        >
          {index === at && (
            <motion.span layoutId="chosen" transition={GLIDE} className="box-picked" />
          )}
          <Icon name={action.icon} />
          <span className="box-title">{action.label}</span>
          {(index === 0 || action.keys) && <kbd>{index === 0 ? "↵" : action.keys}</kbd>}
        </div>
      ))}
    </motion.div>
  );
}
