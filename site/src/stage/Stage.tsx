import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import {
  type RefObject,
  useCallback,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react";
import type { Point } from "../../../ui/src/bindings/Point";
import type { Rect } from "../../../ui/src/bindings/Rect";
import { Box } from "../../../ui/src/composer/Box";
import { type Host, useBox } from "../../../ui/src/composer/useBox";
import { lookStyle, PLAIN_LOOK } from "../../../ui/src/lib/look";
import { Highlights } from "../../../ui/src/overlay/Highlights";
import { type Change, initial, type Overlay, reduce } from "../../../ui/src/overlay/model";
import { Notch, type Size } from "../../../ui/src/overlay/Notch";
import { appsLike } from "../apps";
import { useTheme } from "../theme";
import { Pointer } from "./Pointer";
import { ASKED, type Beat, type Desk, EMPTY, lengthOf, SCENES, type Scene } from "./scenes";
import { AppWindow } from "./Windows";

const LOOK = lookStyle(PLAIN_LOOK);
/** Where the pointer waits, as fractions of the screen. */
const HOME: Point = { x: 0.7, y: 0.92 };
const RESTED: Overlay = { ...initial, active: true };

/** Like in the app, and it can start over. */
const live = (overlay: Overlay, change: Change | "again"): Overlay =>
  change === "again" ? { ...RESTED, flash: overlay.flash } : reduce(overlay, change);

/** A Mac that Dex lives on, and four things that happen there. */
export function Stage() {
  const section = useRef<HTMLElement>(null);
  const [index, setIndex] = useState(0);
  /** Counts the times that a scene begins. */
  const [round, setRound] = useState(0);
  const isStill = useReducedMotion() ?? false;
  // For whoever prefers less motion, nothing plays unasked.
  const [isPaused, setPaused] = useState(isStill);
  const isSeen = useSeen(section);
  const runs = isSeen && !isPaused;

  const begin = (next: number) => {
    setIndex(next);
    setRound((before) => before + 1);
  };
  const goOn = useCallback(() => {
    setIndex((before) => (before + 1) % SCENES.length);
    setRound((before) => before + 1);
  }, []);

  return (
    <section className="stage-section" id="see" ref={section} aria-label="What Dex does">
      <Mac index={index} round={round} runs={runs} onEnd={goOn} />
      <div className="acts">
        {SCENES.map((scene, at) => (
          <button
            key={scene.id}
            type="button"
            className="act"
            aria-pressed={at === index}
            onClick={() => {
              setPaused(false);
              begin(at);
            }}
          >
            <span className="act-line">
              {at === index && runs && !isStill && (
                <i
                  key={round}
                  style={{ animationDuration: `${lengthOf(scene.beats("light"))}ms` }}
                />
              )}
            </span>
            <b className="act-title">{scene.title}</b>
            <span className="act-text">{scene.text}</span>
          </button>
        ))}
      </div>
      <button
        type="button"
        className="stage-pause"
        aria-label={isPaused ? "Play the demo" : "Pause the demo"}
        onClick={() => {
          if (isPaused) begin(index);
          setPaused(!isPaused);
        }}
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path
            d={
              isPaused
                ? "M5 3.200v9.600l7.600-4.800z"
                : "M4.500 3.200h2.200v9.600H4.500zM9.300 3.200h2.200v9.600H9.300z"
            }
          />
        </svg>
      </button>
    </section>
  );
}

type MacProps = { index: number; round: number; runs: boolean; onEnd: () => void };

function Mac({ index, round, runs, onEnd }: MacProps) {
  const glass = useRef<HTMLDivElement>(null);
  const { theme } = useTheme();
  const [overlay, change] = useReducer(live, RESTED);
  const scene = SCENES[index] as Scene;
  const [desk, setDesk] = useState<Desk>({ ...EMPTY, ...scene.start });
  const screen = useSize(glass);
  const at = useRef(HOME);
  const act = useRef<(beat: Beat) => void>(() => {});
  const end = useRef(onEnd);
  const shade = useRef(theme);

  // Nothing here opens or copies anything of the visitor.
  const host = useMemo<Host>(
    () => ({ findApps: async (text) => appsLike(text), ask: async () => {}, copy: async () => {} }),
    [],
  );
  const box = useBox(host);

  useEffect(() => {
    end.current = onEnd;
    shade.current = theme;
    act.current = (beat) => {
      if (beat === "press") return change({ type: "hands", cue: { type: "press" } });
      if (beat === "enter") return box.perform(box.result.actions[0]);
      if ("wait" in beat) return;
      if ("dex" in beat) return change(beat.dex);
      if ("desk" in beat) {
        setDesk((before) => ({ ...before, ...beat.desk }));
        if (typeof beat.desk.typed === "string") box.setText(beat.desk.typed);
        return;
      }
      if ("opens" in beat) {
        return setDesk((before) => ({ ...before, open: [...before.open, beat.opens] }));
      }
      const area = (spot: string) => areaOf(glass.current, spot);
      if ("point" in beat) {
        const to = middle(area(beat.point));
        const cue = { type: "glide", from: at.current, to, millis: beat.millis } as const;
        at.current = to;
        return change({ type: "hands", cue });
      }
      if ("field" in beat) {
        const field = beat.field ? area(beat.field) : null;
        return change({ type: "hands", cue: { type: "typing", area: field } });
      }
      const isMark = "mark" in beat;
      change({
        type: "action",
        id: ASKED,
        action: isMark
          ? { type: "annotate", area: area(beat.mark), label: beat.label }
          : {
              type: "click",
              at: middle(area(beat.asks)),
              button: "left",
              double: false,
              name: null,
              into: false,
            },
        summary: isMark ? "" : beat.summary,
        status: isMark ? { type: "done" } : { type: "awaiting_approval", reason: "risky_target" },
      });
    };
  });

  // The visitor has clicked what Dex marked.
  const before = useRef(theme);
  useEffect(() => {
    if (before.current === theme) return;
    before.current = theme;
    if (scene.id !== "shows") return;
    change({ type: "quiet" });
    change({ type: "feeling", feeling: "praised" });
  }, [theme, scene]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: each round begins at the beginning
  useEffect(() => {
    if (!runs) return;
    change("again");
    setDesk({ ...EMPTY, ...scene.start });
    at.current = HOME;
    let time = 0;
    const timers = scene.beats(shade.current).map((beat) => {
      const timer = window.setTimeout(() => act.current(beat), time);
      if (typeof beat === "object" && "wait" in beat) time += beat.wait;
      return timer;
    });
    timers.push(window.setTimeout(() => end.current(), time));
    return () => timers.forEach(window.clearTimeout);
  }, [runs, scene, round]);

  const isTyping = desk.typed !== null;
  const front = desk.open.at(-1);
  return (
    <div className="mac" aria-hidden="true">
      <div className="mac-glass" ref={glass} style={LOOK}>
        <picture className="mac-paper">
          <img src="./desk-day.webp" alt="" width={1760} height={1100} data-by="light" />
          <img
            src="./desk-night.webp"
            alt=""
            width={1760}
            height={1100}
            data-by="dark"
            loading="lazy"
          />
        </picture>
        <MenuBar app={front} />
        <div className="desk">
          <AnimatePresence>
            {desk.open.map((name) => (
              <AppWindow key={name} name={name} desk={desk} />
            ))}
          </AnimatePresence>
        </div>
        <Highlights items={overlay.highlights} asking={overlay.asking} />
        <Pointer work={overlay.work} screen={screen} />
        <div className="mac-notch" data-hidden={isTyping}>
          <Notch overlay={overlay} look={PLAIN_LOOK} />
        </div>
        <div className="mac-box" data-shown={isTyping}>
          <Box box={box} look={PLAIN_LOOK} open={isTyping} />
        </div>
        <AnimatePresence>
          {desk.keys && (
            <motion.div
              key={desk.keys}
              className="keys"
              initial={{ opacity: 0, y: 10, scale: 0.94 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 6 }}
              transition={{ duration: 0.16, ease: "easeOut" }}
            >
              {desk.keys.split(" ").map((key) => (
                <kbd key={key}>{key}</kbd>
              ))}
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
}

function MenuBar({ app = "Finder" }: { app?: string | undefined }) {
  const now = useClock();
  const inThisPlace = (options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat(undefined, options).format(now);
  return (
    <div className="menu-bar">
      <b>{app}</b>
      <span>File</span>
      <span>Edit</span>
      <span>View</span>
      <time>
        <i>{inThisPlace({ weekday: "short", day: "numeric", month: "short" })}</i>
        {inThisPlace({ hour: "2-digit", minute: "2-digit" })}
      </time>
    </div>
  );
}

function useClock() {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), 10_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/** Whether enough of an element is on the screen to watch it. */
function useSeen(element: RefObject<HTMLElement | null>) {
  const [isSeen, setSeen] = useState(false);
  useEffect(() => {
    if (!element.current) return;
    const seen = new IntersectionObserver(([entry]) => setSeen(entry?.isIntersecting ?? false), {
      rootMargin: "-25% 0px -25% 0px",
    });
    seen.observe(element.current);
    return () => seen.disconnect();
  }, [element]);
  return isSeen;
}

function useSize(element: RefObject<HTMLElement | null>): Size {
  const [size, setSize] = useState<Size>({ width: 1, height: 1 });
  useEffect(() => {
    if (!element.current) return;
    const { current } = element;
    const observer = new ResizeObserver(() =>
      setSize({ width: current.clientWidth, height: current.clientHeight }),
    );
    observer.observe(current);
    return () => observer.disconnect();
  }, [element]);
  return size;
}

const middle = ({ x, y, width, height }: Rect): Point => ({ x: x + width / 2, y: y + height / 2 });

/** Where something in a window is, as fractions of the screen. */
function areaOf(glass: HTMLElement | null, spot: string): Rect {
  const element = glass?.querySelector(`[data-spot="${spot}"]`);
  if (!glass || !element) return { x: 0.5, y: 0.5, width: 0, height: 0 };
  const [outer, inner] = [glass.getBoundingClientRect(), element.getBoundingClientRect()];
  return {
    x: (inner.x - outer.x) / outer.width,
    y: (inner.y - outer.y) / outer.height,
    width: inner.width / outer.width,
    height: inner.height / outer.height,
  };
}
